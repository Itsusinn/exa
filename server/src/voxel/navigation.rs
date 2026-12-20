//! Local terrain routes. Only the shared character controller moves the actor.
//! Recheck cached segments against the live grid, and handle other actors,
//! steering, stalls and target changes in the caller.

use exa_protocol::{
    block_parts, road_step, valid_block, valid_position, AIR, GRAVEL, PLANK, WATER,
};
use exa_simulation::{
    clear_line_grid, distance, grid::Grid, overlaps_block, overlaps_grid, RADIUS,
};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

type Feet = [f32; 3];

pub(super) const MAX_EXPANSIONS: usize = 384;
const RADIUS_XZ: i32 = 20;
const HALF_LEVELS: i32 = 16;
const MAX_NODES: usize = 512;
const MAX_WAYPOINTS: usize = 64;
const DIRECTIONS: [[i32; 2]; 4] = [[1, 0], [0, 1], [-1, 0], [0, -1]];

#[derive(Clone, Copy, Debug)]
pub(super) enum Goal {
    /// Reach the cell centre at the nearest half-metre foot level.
    At(Feet),
    /// Accept a visible stance within 1.25 m, including a neighboring cell.
    /// The caller still checks actor collisions and permission to attack.
    Approach(Feet),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    /// Invalid coordinates, unknown target or no supported start.
    InvalidEndpoint,
    OutOfRange,
    /// No path in the local walking graph.
    NoRoute,
    /// Work or storage cap reached. No partial route is returned.
    Exhausted,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Work {
    pub expanded: usize,
    pub checked: usize,
    pub discovered: usize,
    pub peak_queue: usize,
}

#[derive(Debug, PartialEq)]
pub(super) struct Search {
    pub route: Result<Vec<Feet>, Failure>,
    pub work: Work,
}

/// X/Z cell and twice the foot height. Never merge different floors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Stand(i32, i32, i32);

impl Stand {
    fn nearest([x, y, z]: Feet) -> Self {
        Self(x.floor() as i32, (y * 2.).round() as i32, z.floor() as i32)
    }

    fn feet(self) -> Feet {
        [
            self.0 as f32 + 0.5,
            self.1 as f32 * 0.5,
            self.2 as f32 + 0.5,
        ]
    }

    fn support(self) -> [i32; 3] {
        [self.0, (self.1 - 1).div_euclid(2), self.2]
    }

    fn inside(self, origin: Self) -> bool {
        (self.0 - origin.0).abs() <= RADIUS_XZ
            && (self.2 - origin.2).abs() <= RADIUS_XZ
            && (self.1 - origin.1).abs() <= HALF_LEVELS
    }

    fn estimate(self, end: Self) -> i32 {
        ((self.0 - end.0).abs() + (self.2 - end.2).abs()).max((self.1 - end.1).abs())
    }

    fn supported_by(self, block: u8) -> bool {
        if self.1 % 2 == 0 {
            full(block)
        } else {
            road_step(block)
        }
    }

    /// Within half a metre of the current feet there is at most one walkable
    /// surface in the next column. No height map or scans down to bedrock.
    fn neighbor(self, grid: &Grid, [dx, dz]: [i32; 2]) -> Option<Self> {
        let (x, y, z) = (self.0 + dx, self.1 / 2, self.2 + dz);
        let at = grid.get([x, y, z]);
        let height = if road_step(at) {
            y * 2 + 1
        } else if self.1 % 2 != 0 && matches!(at, GRAVEL | PLANK) {
            // Second lift in simulation::physics::climbs_step.
            y * 2 + 2
        } else if at == AIR {
            let below = grid.get([x, y - 1, z]);
            if full(below) {
                y * 2
            } else if self.1 % 2 == 0 && road_step(below) {
                y * 2 - 1
            } else {
                return None;
            }
        } else {
            return None;
        };
        Some(Self(x, height, z))
    }
}

fn full(block: u8) -> bool {
    valid_block(block) && !matches!(block, AIR | WATER) && block_parts(block).is_none()
}

/// Cover the entire swept rectangle, including for an off-centre start.
/// Adjacent samples are at most 0.5 m apart, less than the shared box width.
/// Calls are limited to offsets of at most one cell per axis.
fn clear(grid: &Grid, [x, _, z]: Feet, [tx, _, tz]: Feet, y: f32) -> bool {
    let nx = if x == tx { 0 } else { 2 };
    let nz = if z == tz { 0 } else { 2 };
    (0..=nx).all(|i| {
        (0..=nz).all(|j| {
            !overlaps_grid(
                [
                    x + (tx - x) * i as f32 * 0.5,
                    y,
                    z + (tz - z) * j as f32 * 0.5,
                ],
                grid,
            )
        })
    })
}

/// A first waypoint may recenter the actor on a supporting face that is
/// already under its footprint, even while straddling a cell boundary.
fn can_center(grid: &Grid, feet: Feet, stand: Stand) -> bool {
    let center = stand.feet();
    let cell = stand.support();
    let block = grid.get(cell);
    (feet[1] - center[1]).abs() <= 0.02
        && stand.supported_by(block)
        && overlaps_block([feet[0], cell[1] as f32, feet[2]], cell, block)
        && clear(grid, feet, center, center[1])
}

fn anchor(grid: &Grid, [x, y, z]: Feet) -> Option<Stand> {
    let feet = [x, y, z];
    let base = Stand::nearest(feet);
    if can_center(grid, feet, base) {
        return Some(base);
    }
    for i in (x - RADIUS).floor() as i32..=(x + RADIUS).floor() as i32 {
        for k in (z - RADIUS).floor() as i32..=(z + RADIUS).floor() as i32 {
            let candidate = Stand(i, base.1, k);
            if candidate != base && can_center(grid, feet, candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

/// Both ends have known support. The source is already clear. Check the
/// whole horizontal sweep at the higher level, including the controller's
/// lift margin, and the landing at its actual height. Never step diagonally.
fn traversable(grid: &Grid, a: Stand, b: Stand) -> bool {
    let from = a.feet();
    let to = b.feet();
    if a.1 == b.1 {
        let mid = [(from[0] + to[0]) * 0.5, from[1], (from[2] + to[2]) * 0.5];
        if a.1 % 2 != 0 {
            // Two half treads can face away from each other, leaving a
            // metre-wide hole. A half-metre gap still fits under the box.
            let probe = [mid[0], mid[1].floor(), mid[2]];
            if ![a, b]
                .iter()
                .any(|s| overlaps_block(probe, s.support(), grid.get(s.support())))
            {
                return false;
            }
        }
        return !overlaps_grid(mid, grid) && !overlaps_grid(to, grid);
    }
    let top = from[1].max(to[1]);
    clear(grid, from, to, top)
        && (a.1 > b.1 || clear(grid, from, to, top + 0.01))
        && (a.1 < b.1 || !overlaps_grid(to, grid))
}

/// Use the original endpoints, including the initial feet for the first
/// segment. The instantaneous Y while falling off a tread is not a stance.
pub(super) fn segment_clear(grid: &Grid, from: Feet, to: Feet) -> bool {
    if !valid_position(from) || !valid_position(to) {
        return false;
    }
    let a = Stand::nearest(from);
    let b = Stand::nearest(to);
    if b.feet() != to {
        return false;
    }
    if from != a.feet() || a == b {
        return can_center(grid, from, b);
    }
    let delta = [b.0 - a.0, b.2 - a.2];
    DIRECTIONS.contains(&delta)
        && a.supported_by(grid.get(a.support()))
        && !overlaps_grid(from, grid)
        && a.neighbor(grid, delta) == Some(b)
        && traversable(grid, a, b)
}

impl Goal {
    fn reached(self, grid: &Grid, stand: Stand, end: Stand) -> bool {
        match self {
            Self::At(_) => stand == end,
            Self::Approach(target) => {
                let p = stand.feet();
                let chest = |[x, y, z]: Feet| [x, y + 1., z];
                (p[1] - target[1]).abs() <= 0.52
                    && distance(p, target) <= 1.25
                    && clear_line_grid(chest(p), chest(target), grid)
            }
        }
    }
}

/// Unit-cost cardinal A*. A caller can debit a shared tick budget by
/// work.expanded (at most four neighbor checks each). An empty success
/// means already there. Otherwise steer to each waypoint in order.
pub(super) fn find_path(grid: &Grid, start: Feet, goal: Goal, budget: usize) -> Search {
    let mut work = Work::default();
    let route = search(grid, start, goal, budget.min(MAX_EXPANSIONS), &mut work);
    Search { route, work }
}

fn search(
    grid: &Grid,
    start: Feet,
    goal: Goal,
    budget: usize,
    work: &mut Work,
) -> Result<Vec<Feet>, Failure> {
    let (target, allowance) = match goal {
        Goal::At(p) => (p, 0),
        Goal::Approach(p) => (p, 2),
    };
    if !valid_position(start)
        || !valid_position(target)
        || !valid_block(grid.get(target.map(|v| v.floor() as i32)))
    {
        return Err(Failure::InvalidEndpoint);
    }
    if budget == 0 {
        return Err(Failure::Exhausted);
    }
    let origin = anchor(grid, start).ok_or(Failure::InvalidEndpoint)?;
    let end = Stand::nearest(target);
    if !end.inside(origin) {
        return Err(Failure::OutOfRange);
    }
    // A nearby stance may save up to two horizontal edges. Break cost ties
    // by remaining distance then XYZ, independent of insertion or hash order.
    let entry = |p: Stand, cost: i32| {
        let h = p.estimate(end);
        Reverse((cost + (h - allowance).max(0), h, p, cost))
    };
    let mut queue = BinaryHeap::from([entry(origin, 0)]);
    let mut seen = BTreeMap::from([(origin, (0, origin))]);
    work.discovered = 1;
    work.peak_queue = 1;
    while let Some(Reverse((_, _, here, cost))) = queue.pop() {
        if seen[&here].0 != cost {
            continue;
        }
        if goal.reached(grid, here, end) {
            let recenter = start != origin.feet();
            let len = cost as usize + usize::from(recenter);
            if len > MAX_WAYPOINTS {
                return Err(Failure::Exhausted);
            }
            let mut path = Vec::with_capacity(len);
            let mut node = here;
            while node != origin {
                path.push(node.feet());
                node = seen[&node].1;
            }
            if recenter {
                path.push(origin.feet());
            }
            path.reverse();
            return Ok(path);
        }
        if work.expanded == budget {
            return Err(Failure::Exhausted);
        }
        work.expanded += 1;
        for delta in DIRECTIONS {
            work.checked += 1;
            let Some(next) = here.neighbor(grid, delta) else {
                continue;
            };
            if !next.inside(origin)
                || seen.get(&next).is_some_and(|&(old, _)| old <= cost + 1)
                || !traversable(grid, here, next)
            {
                continue;
            }
            if queue.len() == MAX_NODES || (seen.len() == MAX_NODES && !seen.contains_key(&next)) {
                return Err(Failure::Exhausted);
            }
            seen.insert(next, (cost + 1, here));
            queue.push(entry(next, cost + 1));
            work.discovered = seen.len();
            work.peak_queue = work.peak_queue.max(queue.len());
        }
    }
    Err(Failure::NoRoute)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::{
        Body, Equipment, EquipmentKind, FurnitureFacing, FurnitureKind, PlayerInput, ROAD_LANDING,
        ROAD_STEP, STONE,
    };
    use exa_simulation::step_in_grid;

    fn floor(x0: i32, x1: i32, z0: i32, z1: i32) -> Grid {
        let mut g = Grid::empty();
        for x in x0..=x1 {
            for z in z0..=z1 {
                g.set([x, 0, z], STONE);
            }
        }
        g
    }

    fn walk(g: &Grid, start: Feet, goal: Goal) -> Vec<Feet> {
        let search = find_path(g, start, goal, MAX_EXPANSIONS);
        let path = search.route.unwrap();
        assert!(path.len() <= MAX_WAYPOINTS);
        let mut body = Body {
            position: start,
            grounded: true,
            ..Default::default()
        };
        let mut from = start;
        for &to in &path {
            assert!(segment_clear(g, from, to), "{from:?} -> {to:?}");
            for _ in 0..48 {
                let dx = to[0] - body.position[0];
                let dz = to[2] - body.position[2];
                let arrived = dx.hypot(dz) < 0.03;
                if arrived && body.grounded && (to[1] - body.position[1]).abs() < 0.02 {
                    break;
                }
                step_in_grid(
                    &mut body,
                    PlayerInput {
                        yaw: dx.atan2(-dz),
                        forward: if arrived { 0. } else { 0.32 },
                        ..Default::default()
                    },
                    g,
                    &[],
                );
                assert!(!overlaps_grid(body.position, g), "{body:?}");
            }
            assert!(
                body.grounded && distance(body.position, to) < 0.04,
                "{from:?} -> {to:?}: {body:?}"
            );
            from = to;
        }
        path
    }

    fn courtyard() -> Grid {
        let mut g = floor(1, 15, 1, 15);
        for z in 4..=11 {
            for x in 5..=11 {
                if x == 5 || x == 11 || z == 4 {
                    g.set([x, 1, z], STONE);
                }
            }
        }
        g
    }

    #[test]
    fn u_detour_is_stable_and_reaches_a_visible_neighbor() {
        let g = courtyard();
        let start = [8.5, 1., 6.5];
        let goal = Goal::Approach([8.5, 1., 2.5]);
        let path = walk(&g, start, goal);
        assert!(path.contains(&[4.5, 1., 12.5]));
        assert_eq!(path.last(), Some(&[7.5, 1., 2.5]));
        assert_eq!(find_path(&g, start, goal, MAX_EXPANSIONS).route, Ok(path));
    }

    #[test]
    fn doorway_rechecks_edits_and_changed_target() {
        let mut g = floor(1, 8, 1, 7);
        for z in 1..=7 {
            for y in 1..=3 {
                if z != 3 || y == 3 {
                    g.set([4, y, z], STONE);
                }
            }
        }
        let start = [2.72, 1.001, 5.2];
        let end = Goal::At([7.5, 1., 3.5]);
        let path = walk(&g, start, end);
        let door = [4.5, 1., 3.5];
        let before = [3.5, 1., 3.5];
        assert!(path.contains(&door));
        for block in [FurnitureKind::Chair.block(FurnitureFacing::PosZ), STONE] {
            g.set([4, 1, 3], block);
            assert!(!segment_clear(&g, before, door));
            assert_eq!(find_path(&g, start, end, 100).route, Err(Failure::NoRoute));
        }
        g.set([4, 1, 3], AIR);
        g.set([4, 2, 3], STONE);
        assert!(!segment_clear(&g, before, door));
        assert_eq!(find_path(&g, start, end, 100).route, Err(Failure::NoRoute));
        let next = Goal::At([1.5, 1., 2.5]);
        assert_eq!(walk(&g, start, next).last(), Some(&[1.5, 1., 2.5]));
    }

    #[test]
    fn stairs_walk_both_ways_and_need_real_risers_and_lift_clearance() {
        let mut g = floor(2, 7, 4, 4);
        let start = [2.5, 1., 4.5];
        let end = [7.5, 2., 4.5];
        for x in 5..=7 {
            g.set([x, 1, 4], PLANK);
        }
        for tread in ROAD_STEP..=ROAD_LANDING {
            g.set([4, 1, 4], tread);
            let up = walk(&g, start, Goal::At(end));
            assert!(up.contains(&[4.5, 1.5, 4.5]));
            walk(&g, end, Goal::At(start));
        }
        for (p, block) in [([4, 1, 4], AIR), ([5, 1, 4], STONE), ([3, 3, 4], STONE)] {
            let mut blocked = g.clone();
            blocked.set(p, block);
            assert_eq!(
                find_path(&blocked, start, Goal::At(end), 20).route,
                Err(Failure::NoRoute)
            );
        }
        g.set([3, 1, 4], ROAD_STEP + 1);
        g.set([4, 1, 4], ROAD_STEP + 3);
        assert!(!segment_clear(&g, [3.5, 1.5, 4.5], [4.5, 1.5, 4.5]));
    }

    #[test]
    fn tread_pairs_require_continuous_support() {
        let mut g = floor(2, 3, 4, 4);
        let a = [2.5, 1.5, 4.5];
        let b = [3.5, 1.5, 4.5];
        for left in ROAD_STEP..=ROAD_LANDING {
            for right in ROAD_STEP..=ROAD_LANDING {
                g.set([2, 1, 4], left);
                g.set([3, 1, 4], right);
                if left == ROAD_STEP + 1 && right == ROAD_STEP + 3 {
                    assert!(!segment_clear(&g, a, b));
                } else {
                    walk(&g, a, Goal::At(b));
                    walk(&g, b, Goal::At(a));
                }
            }
        }
    }

    #[test]
    fn same_column_different_floors_requires_the_stairs() {
        let mut g = floor(0, 7, 5, 5);
        let start = [1.5, 1., 5.5];
        let end = [1.5, 4., 5.5];
        for x in 0..=7 {
            g.set([x, 3, 6], PLANK);
        }
        g.set([1, 3, 5], PLANK);
        assert_eq!(
            find_path(&g, start, Goal::Approach(end), 64).route,
            Err(Failure::NoRoute)
        );
        for k in 0..3 {
            g.set([2 + 2 * k, 1 + k, 5], ROAD_STEP + 3);
            g.set([3 + 2 * k, 1 + k, 5], GRAVEL);
            g.set([2 + 2 * k, k, 5], GRAVEL);
        }
        // A two-cell doorway does not have the extra headroom to lift.
        assert_eq!(
            find_path(&g, start, Goal::At(end), 64).route,
            Err(Failure::NoRoute)
        );
        g.set([1, 3, 5], AIR);
        g.set([0, 3, 5], PLANK);
        let bottom = [0.5, 1., 5.5];
        let top = [0.5, 4., 5.5];
        walk(&g, bottom, Goal::At(top));
        walk(&g, top, Goal::At(bottom));
    }

    #[test]
    fn no_corner_cutting_cliff_or_water_crossing() {
        let mut g = floor(4, 5, 4, 5);
        let start = [4.5, 1., 4.5];
        let end = [5.5, 1., 5.5];
        for block in [AIR, WATER, STONE] {
            for [x, z] in [[4, 5], [5, 4]] {
                g.set([x, 0, z], block);
                if block == STONE {
                    g.set([x, 1, z], STONE);
                }
            }
            assert!(!segment_clear(&g, start, end));
            assert_eq!(
                find_path(&g, start, Goal::At(end), 32).route,
                Err(Failure::NoRoute)
            );
        }
        g.set([4, 1, 4], STONE);
        g.set([4, 1, 5], AIR);
        g.set([5, 1, 4], AIR);
        assert_eq!(
            find_path(&g, [4.5, 2., 4.5], Goal::At(end), 32).route,
            Err(Failure::NoRoute)
        );
    }

    #[test]
    fn signed_seam_and_unknown_support_head_and_target() {
        let mut g = Grid::unknown();
        for x in [-16, 0] {
            assert!(g.apply_chunk([x, 0, -16], &[AIR; 4096]));
            assert!(g.apply_chunk([x, 16, -16], &[AIR; 4096]));
        }
        for x in -4..=2 {
            g.set([x, 14, -2], STONE);
        }
        let start = [-3.81, 15.001, -1.7];
        let end = Goal::At([2.5, 15., -1.5]);
        walk(&g, start, end);
        g.blocks.remove(&[0, 16, -16]);
        assert_eq!(find_path(&g, start, end, 50).route, Err(Failure::NoRoute));
        g.blocks.remove(&[0, 0, -16]);
        assert_eq!(
            find_path(&g, start, end, 50).route,
            Err(Failure::InvalidEndpoint)
        );
        g.blocks.remove(&[-16, 0, -16]);
        let unsupported = [-3.5, 16., -1.5];
        assert_eq!(
            find_path(&g, unsupported, Goal::At(unsupported), 10).route,
            Err(Failure::InvalidEndpoint)
        );
    }

    #[test]
    fn a_missing_section_cannot_connect_known_endpoints() {
        let mut g = floor(14, 33, 2, 2);
        let start = [14.5, 1., 2.5];
        let end = Goal::At([33.5, 1., 2.5]);
        assert!(find_path(&g, start, end, 32).route.is_ok());
        g.unload_column([1, 0]);
        assert!(!segment_clear(&g, [15.5, 1., 2.5], [16.5, 1., 2.5]));
        assert_eq!(find_path(&g, start, end, 32).route, Err(Failure::NoRoute));
    }

    #[test]
    fn starts_straddling_a_ledge_require_actual_contact() {
        let g = floor(2, 4, 4, 4);
        let end = Goal::At([2.5, 1., 4.5]);
        let path = walk(&g, [5.15, 1.001, 4.5], end);
        assert_eq!(path[0], [4.5, 1., 4.5]);
        for p in [[5.35, 1., 4.5], [4.5, 1.22, 4.5]] {
            assert_eq!(
                find_path(&g, p, end, 32).route,
                Err(Failure::InvalidEndpoint)
            );
        }
    }

    #[test]
    fn precise_equipment_clearance_and_off_centre_footprint() {
        let mut g = floor(2, 8, 4, 5);
        let start = [2.5, 1., 5.5];
        let end = Goal::At([8.5, 1., 5.5]);
        let mut device = Equipment {
            id: 1,
            revision: 0,
            kind: EquipmentKind::Pipe,
            origin: [5, 2, 5],
            axis: 0,
            contents: vec![],
            internal_energy_j: 0.,
            enabled: false,
            unit_enabled: false,
            utility: None,
            opening: 1.,
            pump_reversed: false,
            pipe_ends: None,
            tank_size: None,
            column_design: None,
            thermal: None,
            reading: None,
        };
        g.equipment.insert(1, device.clone());
        assert!(!segment_clear(&g, [4.5, 1., 5.5], [5.5, 1., 5.5]));
        assert!(walk(&g, start, end).contains(&[5.5, 1., 4.5]));
        // The half-step puts the head inside the next cell. It still
        // clears a horizontal pipe but hits a rack at the same origin.
        device.origin = [5, 3, 5];
        g.equipment.insert(1, device.clone());
        g.set([5, 1, 5], ROAD_LANDING);
        assert!(walk(&g, start, end).contains(&[5.5, 1.5, 5.5]));
        device.kind = EquipmentKind::PipeRack;
        g.equipment.insert(1, device);
        assert!(!segment_clear(&g, [4.5, 1., 5.5], [5.5, 1.5, 5.5]));
        g.set([2, 1, 4], STONE);
        assert_eq!(
            find_path(&g, [2.5, 1., 5.1], end, 50).route,
            Err(Failure::InvalidEndpoint)
        );
    }

    #[test]
    fn invalid_input_and_budget_limits_are_distinct_from_no_route() {
        let g = floor(1, 50, 1, 50);
        let start = [24.5, 1., 24.5];
        assert_eq!(find_path(&g, start, Goal::At(start), 1).route, Ok(vec![]));
        assert_eq!(
            find_path(&g, [f32::NAN; 3], Goal::At(start), 1).route,
            Err(Failure::InvalidEndpoint)
        );
        assert_eq!(
            find_path(&g, start, Goal::At([46.5, 1., 24.5]), 10).route,
            Err(Failure::OutOfRange)
        );
        for budget in [0, 1, 20, usize::MAX] {
            let search = find_path(&g, start, Goal::At([24.5, 5., 24.5]), budget);
            assert_eq!(search.route, Err(Failure::Exhausted));
            assert_eq!(search.work.expanded, budget.min(MAX_EXPANSIONS));
            assert_eq!(search.work.checked, search.work.expanded * 4);
            assert!(search.work.discovered <= MAX_NODES && search.work.peak_queue <= MAX_NODES);
        }
    }

    #[test]
    fn long_serpentine_path_is_never_returned_as_partial_success() {
        let mut g = floor(1, 17, 1, 17);
        for (x, gap) in [(4, 17), (7, 1), (10, 17), (13, 1)] {
            for z in 1..=17 {
                if z != gap {
                    g.set([x, 1, z], STONE);
                }
            }
        }
        let search = find_path(
            &g,
            [1.5, 1., 1.5],
            Goal::At([15.5, 1., 1.5]),
            MAX_EXPANSIONS,
        );
        assert_eq!(search.route, Err(Failure::Exhausted));
        assert!(search.work.expanded < MAX_EXPANSIONS);
    }
}
