//! One resident, one fixed indoor segment. Only the caller schedules active
//! columns and commits positions to the live occupancy index, in stable order.
use super::{actor_bounds, feet, interior, walkable, Candidate, Cell, Identity, Position};
use exa_protocol::{
    column_at, valid_position, valid_voxel, Body, PlayerInput, CHUNK_EDGE, TICKS_PER_SECOND,
    WORLD_HEIGHT,
};
pub use exa_simulation::targeting::resident::{LOCAL_LIMIT, REACH};
use exa_simulation::{
    container_reachable, distance,
    equipment::CollisionBox,
    grid::Grid,
    step_in_grid,
    targeting::resident::{Sight, CONTACT_EPS as EPS},
    DT, SPEED,
};

// Never snap to an endpoint or integrate a missed tick.
const STRIDE: f32 = 1.2 * DT;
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

    /// Check the expected identity and proximity without requiring aim.
    /// Greeting is neither required nor proof of visibility.
    pub fn can_interact(&self, player: u32, target: Identity, local: &Local<'_>) -> bool {
        target == self.0.identity
            && local
                .ready(self.0.position)
                .is_some_and(|sight| sight.visible(player))
    }

    /// Return the live patrol's identity only on a confirmed hit.
    /// target_distance includes the same visibility check as can_interact.
    pub(in crate::voxel) fn targeted_by(
        &self,
        player: u32,
        yaw: f32,
        pitch: f32,
        local: &Local<'_>,
    ) -> Option<Identity> {
        local
            .ready(self.0.position)?
            .target_distance(player, yaw, pitch)?;
        Some(self.0.identity)
    }

    /// Exactly one 30 Hz step per active world tick; no catch-up on wake.
    pub fn step(&mut self, tick: u64, local: &Local<'_>) -> Behavior {
        let f = &mut self.0;
        let from = f.position;
        let Some(sight) = local.ready(from) else {
            return Behavior::Blocked;
        };
        if let Some(&(id, p)) = local
            .players
            .iter()
            .filter(|&&(id, _)| sight.visible(id))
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
    standing_cells(position).all(|cell| walkable(grid, cell))
}

pub(in crate::voxel) fn standing_cells(position: Position) -> impl Iterator<Item = Cell> {
    let area = actor_bounds(position);
    let cells = move |i: usize| area.min[i].floor() as i32..=area.max[i].floor() as i32;
    let y = position[1].floor() as i32;
    cells(0).flat_map(move |x| cells(2).map(move |z| [x, y, z]))
}

impl Local<'_> {
    fn actors(&self) -> impl Iterator<Item = Position> + '_ {
        self.players
            .iter()
            .map(|&(_, p)| p)
            .chain(self.others.iter().copied())
    }

    fn ready(&self, from: Position) -> Option<Sight<'_>> {
        let sight = Sight::new(self.grid, from, self.players, self.others, self.vehicles)?;
        (standing(self.grid, from) && self.clear_path(from, from)).then_some(sight)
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
}

#[test]
fn greeting_and_proximity_do_not_require_crosshair_contact() {
    use exa_model::community::Faction;
    let mut grid = Grid::empty();
    grid.set([8, 0, 8], exa_protocol::PLANK);
    let identity = Identity::for_home(1, [0, 0], Faction::ValleyAid).unwrap();
    let facts = Facts {
        identity,
        start: [8, 1, 8],
        end: [9, 1, 8],
        position: [8.5, 1., 8.5],
        yaw: 0.,
        outbound: true,
        wait_ticks: 0,
    };
    let mut patrol = Patrol::restore(1, facts, &grid).unwrap();
    let local = Local {
        grid: &grid,
        players: &[(7, [8.5, 1., 10.5])],
        others: &[],
        vehicles: &[],
    };
    let sight = Sight::new(&grid, facts.position, local.players, &[], &[]).unwrap();
    assert!(sight.target_distance(7, 0., 0.).is_some());
    assert_eq!(sight.target_distance(7, std::f32::consts::PI, 0.), None);
    assert!(sight.visible(7));
    assert!(patrol.can_interact(7, identity, &local));
    assert_eq!(patrol.targeted_by(7, 0., 0., &local), Some(identity));
    assert_eq!(patrol.step(1, &local), Behavior::Greeting(7));
    assert_eq!(
        patrol.targeted_by(7, std::f32::consts::PI, 0., &local),
        None
    );
    assert_eq!(patrol.facts().position, facts.position);
}

#[cfg(test)]
mod tests;
