//! World scheduling only. Patrol owns movement and greeting, Sight owns
//! visibility, and the relief calendar runs independently of these observers.
use super::{
    survivors::{
        actor_bounds,
        patrol::{Local, LOCAL_LIMIT, REACH},
    },
    GameMode, Grid, LifePhase, VoxelWorld,
};
use exa_protocol::{column_at, valid_position};
use exa_simulation::{distance, equipment::CollisionBox, RADIUS};

#[cfg(test)]
mod tests;

type Feet = [f32; 3];
const ACTIVE: f32 = 32.;

fn columns(area: CollisionBox) -> impl Iterator<Item = [i32; 2]> {
    let [x0, z0] = column_at(area.min);
    let [x1, z1] = column_at(area.max);
    (x0..=x1).flat_map(move |x| (z0..=z1).map(move |z| [x, z]))
}

/// Discard after this operation. Owning the slices lets the caller release
/// the roster read borrow before stepping exactly one resident.
#[derive(Default)]
pub(super) struct Neighborhood {
    players: Vec<(u32, Feet)>,
    others: Vec<Feet>,
    vehicles: Vec<CollisionBox>,
}

impl Neighborhood {
    pub(super) fn local<'a>(&'a self, grid: &'a Grid) -> Local<'a> {
        Local {
            grid,
            players: &self.players,
            others: &self.others,
            vehicles: &self.vehicles,
        }
    }
}

fn push<T>(items: &mut Vec<T>, value: T) -> Option<()> {
    if items.len() >= LOCAL_LIMIT {
        return None;
    }
    items.push(value);
    Some(())
}

impl VoxelWorld {
    fn active_residents(&self) -> Vec<u32> {
        let Some(roster) = self.frontier.roster.as_ref().filter(|r| !r.is_empty()) else {
            return vec![];
        };
        let observers: Vec<_> = self
            .players
            .iter()
            .filter(|(_, p)| p.life_phase() == LifePhase::Alive && !p.connection.tx.is_closed())
            .map(|(&id, p)| {
                self.frontier
                    .fleet
                    .driven_by(id)
                    .map_or(p.character.body.position, |v| v.state.pose.driver_feet())
            })
            .filter(|&feet| valid_position(feet))
            .collect();
        // nearby unions and sorts the canonical IDs even for overlapping views.
        let homes = observers.iter().flat_map(|&p| {
            columns(CollisionBox {
                min: p.map(|v| v - ACTIVE),
                max: p.map(|v| v + ACTIVE),
            })
        });
        let mut ids = roster.nearby(homes);
        ids.retain(|&id| {
            roster.patrol(id).is_some_and(|patrol| {
                let feet = patrol.facts().position;
                observers.iter().any(|&p| distance(feet, p) <= ACTIVE)
            })
        });
        ids
    }

    /// Resolve the current resident before every step or interaction check.
    /// None means deny the entire operation, including on any slice overflow.
    pub(super) fn resident_local(&self, id: u32) -> Option<Neighborhood> {
        let roster = self.frontier.roster.as_ref()?;
        let feet = roster.patrol(id)?.facts().position;
        // Both sight segments join points in the resident box or the
        // visitor box at most REACH + 4 mm away. The whole one-cell patrol
        // sweep fits too. Keep extra margin for contact and coordinate rounding.
        const PAD: f32 = REACH + 0.1;
        let body = actor_bounds(feet);
        let area = CollisionBox {
            min: body.min.map(|v| v - PAD),
            max: body.max.map(|v| v + PAD),
        };
        let nearby = |p: Feet| {
            // An unlocatable body cannot be proved outside the query.
            p.iter()
                .all(|v| v.is_finite())
                .then(|| area.overlaps(&actor_bounds(p)))
        };
        let fleet = &self.frontier.fleet;
        let mut data = Neighborhood::default();
        for (&player, p) in &self.players {
            if p.life_phase() != LifePhase::Alive || fleet.driven_by(player).is_some() {
                continue;
            }
            let at = p.character.body.position;
            if !nearby(at)? {
                continue;
            }
            if !p.connection.tx.is_closed()
                && p.profile
                    .uuid
                    .is_some_and(|uuid| roster.check_life(uuid, p.character.life).is_ok())
            {
                push(&mut data.players, (player, at))?;
            } else {
                push(&mut data.others, at)?;
            }
        }
        data.players.sort_unstable_by_key(|p| p.0);
        for other in roster.nearby(columns(area)) {
            if other != id {
                let at = roster.patrol(other)?.facts().position;
                if nearby(at)? {
                    push(&mut data.others, at)?;
                }
            }
        }
        // Npcs indexes feet, not full bodies. Include both radii before
        // testing vertical overlap. No scheduling filter: sleepers block.
        for (_, n) in self.npcs.nearby(feet, PAD + 2. * RADIUS + 0.01) {
            let at = n.body.position;
            if nearby(at)? {
                push(&mut data.others, at)?;
            }
        }
        for bounds in fleet.obstacles(area, None) {
            push(&mut data.vehicles, bounds)?;
        }
        Some(data)
    }

    pub(super) fn step_residents(&mut self) {
        if self.mode != GameMode::Survival {
            return;
        }
        for id in self.active_residents() {
            let Some(data) = self.resident_local(id) else {
                continue;
            };
            let Some(roster) = self.frontier.roster.as_mut() else {
                return;
            };
            if let Err(error) = roster.step(id, self.tick, &data.local(&self.terrain)) {
                tracing::warn!(?error, id, tick = self.tick, "resident step rejected");
            }
        }
    }
}
