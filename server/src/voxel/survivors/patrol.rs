//! One resident, one fixed indoor segment. Only the caller schedules active
//! columns and commits positions to the live occupancy index, in stable order.
use super::{actor_bounds, feet, interior, walkable, Candidate, Cell, Identity, Position};
use exa_protocol::{
    column_at, valid_position, valid_voxel, Body, PlayerInput, CHUNK_EDGE, TICKS_PER_SECOND,
    WORLD_HEIGHT,
};
use exa_simulation::{
    clear_line_grid, container_reachable, distance,
    equipment::{ray_box, CollisionBox},
    grid::Grid,
    overlaps_grid, step_in_grid, DT, EYE_HEIGHT, SPEED,
};

pub const REACH: f32 = 3.0;
pub const LOCAL_LIMIT: usize = 128;
const STRIDE: f32 = 1.2 * DT;
// Rapier leaves a small contact gap. Near the world edge one f32 ULP
// is almost 2 mm. Never snap to an endpoint or integrate a missed tick.
const EPS: f32 = 0.004;
const SECOND: u64 = TICKS_PER_SECOND;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facts {
    pub identity: Identity,
    pub start: Cell,
    pub end: Cell,
    pub position: Position,
    pub yaw: f32,
    pub outbound: bool,
    pub wait_ticks: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patrol(Facts);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Behavior {
    Resting,
    Walking,
    Returning,
    Greeting(u32),
    Blocked,
}

/// Complete, current local reservations. Supply only connected, living,
/// eligible players (server ID and feet), exactly once. Other solid bodies
/// include zombies, other residents and non-interacting actors, excluding
/// self. Include every VehiclePose::occupancy box, including drivers.
/// Never truncate an overflowing query; skip the step and deny interaction.
#[derive(Clone, Copy)]
pub struct Local<'a> {
    pub grid: &'a Grid,
    pub players: &'a [(u32, Position)],
    pub others: &'a [Position],
    pub vehicles: &'a [CollisionBox],
}

impl Facts {
    fn target(&self) -> Position {
        feet(if self.outbound { self.end } else { self.start })
    }

    fn on_segment(&self) -> bool {
        let a = feet(self.start);
        let b = feet(self.end);
        valid_position(self.position)
            && self.position[1] >= a[1]
            && self.position[1] <= a[1] + EPS
            && [0, 2]
                .into_iter()
                .all(|i| (a[i].min(b[i]) - EPS..=a[i].max(b[i]) + EPS).contains(&self.position[i]))
    }

    fn phase(&self) -> u64 {
        u64::from(self.identity.network_id) % SECOND
    }
}

fn heading(a: Position, b: Position) -> f32 {
    (b[0] - a[0]).atan2(a[2] - b[2])
}

fn horizontal(a: Position, b: Position) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

// B3a's interior check requires a known one-cell margin on all sides
// within the single staged column. This remains true even after edits.
fn indoor_cell(p: Cell, home: [i32; 2]) -> bool {
    valid_voxel(p)
        && column_at(feet(p)) == home
        && (1..WORLD_HEIGHT - 4).contains(&p[1])
        && [p[0], p[2]]
            .into_iter()
            .all(|v| (1..CHUNK_EDGE - 1).contains(&v.rem_euclid(CHUNK_EDGE)))
}

impl Patrol {
    /// Use the same staged terrain as the B3a candidate before publication.
    /// Keep a separate reachable storage cell off the segment. No reroll
    /// when none qualifies. Storage plays no role after this point.
    pub fn new(site: &Candidate, staged: &Grid) -> Option<Self> {
        let start = site.room[0];
        let eligible =
            |p| indoor_cell(p, site.identity().home) && interior(staged, p) && walkable(staged, p);
        if !eligible(start) {
            return None;
        }
        let end = site.room[1..=3].iter().copied().find(|&p| {
            eligible(p)
                && site.room[1..].iter().any(|&q| {
                    q != p
                        && walkable(staged, q)
                        && container_reachable(staged, feet(q), site.anchor())
                })
        })?;
        let mut facts = Facts {
            identity: site.identity(),
            start,
            end,
            position: site.position(),
            yaw: heading(site.position(), feet(end)),
            outbound: true,
            wait_ticks: 0,
        };
        facts.wait_ticks = facts.phase() as u8;
        Some(Self(facts))
    }

    pub fn facts(&self) -> Facts {
        self.0
    }

    /// Check structural facts and the occupied footprint in resident terrain.
    /// The outer loader must separately verify identity uniqueness, dynamic
    /// occupancy and provenance. Edits can legitimately block the remote end.
    pub fn restore(seed: u64, f: Facts, grid: &Grid) -> Option<Self> {
        (Self::valid_structure(seed, f) && standing(grid, f.position)).then_some(Self(f))
    }

    /// Local checkpoint facts only. Terrain support and other reservations
    /// are still mandatory when rebuilding a live patrol.
    pub(crate) fn valid_structure(seed: u64, f: Facts) -> bool {
        let [x, y, z] = f.start;
        let [i, j, k] = f.end;
        f.identity.available(seed, |_, _| false)
            && indoor_cell(f.start, f.identity.home)
            && indoor_cell(f.end, f.identity.home)
            && y == j
            && (x - i).abs() + (z - k).abs() == 1
            && f.on_segment()
            && (-std::f32::consts::PI..=std::f32::consts::PI).contains(&f.yaw)
            && u64::from(f.wait_ticks) < 2 * SECOND
            && horizontal(f.position, f.target()) > EPS
            && (f.wait_ticks == 0
                || horizontal(f.position, feet(if f.outbound { f.start } else { f.end })) <= EPS)
    }

    /// Recheck at the interaction commit, after authenticating the caller
    /// and resolving the live target. Greeting is neither required nor proof.
    pub fn can_interact(&self, player: u32, target: Identity, local: &Local<'_>) -> bool {
        target == self.0.identity
            && local.ready(self.0.position)
            && local
                .players
                .iter()
                .any(|&(id, p)| id == player && local.visible(self.0.position, id, p))
    }

    /// Exactly one 30 Hz step per active world tick; no catch-up on wake.
    pub fn step(&mut self, tick: u64, local: &Local<'_>) -> Behavior {
        let f = &mut self.0;
        let from = f.position;
        if !local.ready(from) {
            return Behavior::Blocked;
        }
        if let Some(&(id, p)) = local
            .players
            .iter()
            .filter(|&&(id, p)| local.visible(from, id, p))
            .min_by(|(i, a), (j, b)| {
                distance(from, *a)
                    .total_cmp(&distance(from, *b))
                    .then(i.cmp(j))
            })
        {
            if horizontal(from, p) > EPS {
                f.yaw = heading(from, p);
            }
            return Behavior::Greeting(id);
        }
        if f.wait_ticks > 0 {
            f.wait_ticks -= 1;
            return Behavior::Resting;
        }
        let to = f.target();
        // The two full air cells above each wooden floor cover the entire
        // axis-aligned sweep. Reserve the remaining segment before departing.
        if !walkable(local.grid, f.start)
            || !walkable(local.grid, f.end)
            || !local.clear_path(from, to)
        {
            return Behavior::Blocked;
        }
        let yaw = heading(from, to);
        let input = PlayerInput {
            yaw,
            forward: horizontal(from, to).min(STRIDE) / (SPEED * DT),
            ..Default::default()
        };
        let mut body = Body {
            position: from,
            grounded: true,
            ..Default::default()
        };
        let actors: Vec<_> = local.actors().collect();
        step_in_grid(&mut body, input, local.grid, &actors);
        let next = Facts {
            position: body.position,
            yaw,
            ..*f
        };
        if !body.grounded
            || !next.on_segment()
            || horizontal(from, next.position) > STRIDE + EPS
            || horizontal(next.position, to) >= horizontal(from, to)
            || !standing(local.grid, next.position)
            || !local.clear_path(from, next.position)
        {
            return Behavior::Blocked;
        }
        let behavior = if f.outbound {
            Behavior::Walking
        } else {
            Behavior::Returning
        };
        *f = next;
        if horizontal(f.position, to) <= EPS {
            f.outbound = !f.outbound;
            f.wait_ticks = (SECOND + (f.phase() + SECOND - tick % SECOND) % SECOND) as u8;
        }
        behavior
    }
}

// Test all cells under the box, including both sides of the floor seam.
// Only B3a indoor floors and empty headroom qualify, never water or stairs.
fn standing(grid: &Grid, position: Position) -> bool {
    let area = actor_bounds(position);
    let cells = |i: usize| area.min[i].floor() as i32..=area.max[i].floor() as i32;
    cells(0).all(|x| cells(2).all(|z| walkable(grid, [x, position[1].floor() as i32, z])))
}

impl Local<'_> {
    fn actors(&self) -> impl Iterator<Item = Position> + '_ {
        self.players
            .iter()
            .map(|&(_, p)| p)
            .chain(self.others.iter().copied())
    }

    fn ready(&self, from: Position) -> bool {
        self.players.len() <= LOCAL_LIMIT
            && self.others.len() <= LOCAL_LIMIT
            && self.vehicles.len() <= LOCAL_LIMIT
            && self.players.iter().enumerate().all(|(i, &(id, _))| {
                (1..0x8000_0000).contains(&id)
                    && !self.players[..i].iter().any(|&(other, _)| other == id)
            })
            && self.actors().all(valid_position)
            && self.vehicles.iter().all(|v| {
                (0..3).all(|i| v.min[i].is_finite() && v.max[i].is_finite() && v.min[i] < v.max[i])
            })
            && standing(self.grid, from)
            && self.clear_path(from, from)
    }

    fn clear_path(&self, from: Position, to: Position) -> bool {
        let mut area = actor_bounds(from);
        let end = actor_bounds(to);
        for i in 0..3 {
            area.min[i] = area.min[i].min(end.min[i]);
            area.max[i] = area.max[i].max(end.max[i]);
        }
        !self.actors().any(|p| area.overlaps(&actor_bounds(p)))
            && !self.vehicles.iter().any(|v| area.overlaps(v))
    }

    fn visible(&self, from: Position, id: u32, to: Position) -> bool {
        let eye = |[x, y, z]: Position| [x, y + EYE_HEIGHT, z];
        let (a, b) = (eye(from), eye(to));
        if distance(from, to) > REACH + EPS
            || overlaps_grid(to, self.grid)
            || !clear_line_grid(a, b, self.grid)
        {
            return false;
        }
        let direction = std::array::from_fn(|i| b[i] - a[i]);
        let blocked = |area| ray_box(a, direction, area).is_some_and(|(t, _)| t <= 1.);
        !self.vehicles.iter().copied().any(blocked)
            && !self.others.iter().any(|&p| blocked(actor_bounds(p)))
            && !self
                .players
                .iter()
                .any(|&(other, p)| other != id && blocked(actor_bounds(p)))
    }
}

#[cfg(test)]
mod tests;
