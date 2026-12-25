//! One instantaneous sound on the resident grid. Use authoritative positions at
//! emission (e.g. chest height), then keep only the returned Heard observations.
//! Six face neighbours, one unit per metre plus absorption per occupied cell,
//! including both endpoints. No diagonal leaks between two touching corners.
//!
//! Pass nearby listeners from the spatial index. Rotate sources and, in dense
//! crowds, listener batches by stable ID outside this module. Bound calls per
//! tick as well as sharing a read budget. Suggested strengths: 7 steps, 15
//! melee, 21 construction. The open-air radius is strength - 1 in L1 cells.

use exa_protocol::{
    furniture, valid_block, valid_voxel, AIR, BIRCH_LEAVES, CHEST, LEAVES, PINE_LEAVES,
    ROAD_LANDING, ROAD_STEP, WATER,
};
use exa_simulation::grid::Grid;

type Cell = [i32; 3];
type Position = [f32; 3];

pub(super) const MAX_LISTENERS: usize = 128;
const MAX_STRENGTH: u8 = 21;
const RADIUS: usize = MAX_STRENGTH as usize - 1;
// One origin + all shells in a 3D Manhattan ball (4d² + 2 cells per shell).
const MAX_CELLS: usize = 1 + 4 * RADIUS * (RADIUS + 1) * (2 * RADIUS + 1) / 6 + 2 * RADIUS;
pub(super) const MAX_READS: usize = MAX_CELLS + MAX_LISTENERS * RADIUS;
const UNKNOWN: u8 = u8::MAX;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Heard {
    pub source: Position,
    pub strength: u8,
}

#[derive(Debug)]
pub(super) struct Propagation {
    source: Position,
    arrivals: Vec<(Cell, u8)>,
    pub reads: usize,
    pub exhausted: bool,
    #[cfg(test)]
    pub(super) peak_queue: usize,
}

impl Propagation {
    /// Only requested cells are recorded. On exhaustion, missing cells may be
    /// unresolved. Every positive result still has its exact best strength.
    pub(super) fn heard_at(&self, listener: Position) -> Option<Heard> {
        let p = cell(listener)?;
        let i = self.arrivals.binary_search_by_key(&p, |a| a.0).ok()?;
        Some(Heard {
            source: self.source,
            strength: self.arrivals[i].1,
        })
    }
}

fn cell(position: Position) -> Option<Cell> {
    let p = position.map(|v| v.floor() as i32);
    (position.into_iter().all(f32::is_finite) && valid_voxel(p)).then_some(p)
}

fn distance(a: Cell, b: Cell) -> u32 {
    a[0].abs_diff(b[0]) + a[1].abs_diff(b[1]) + a[2].abs_diff(b[2])
}

// Read terrain only. Treat partial furniture and steps as weak absorbers.
// Device volumes are transparent for now: overlay a pre-indexed occupied-cell
// mask here if available. EquipmentStore::at_cell can scan a whole column per
// sample and its lazy index can rebuild over all devices.
fn absorption(block: u8) -> u8 {
    match block {
        AIR => 0,
        WATER | LEAVES | BIRCH_LEAVES | PINE_LEAVES | CHEST | ROAD_STEP..=ROAD_LANDING => 2,
        b if furniture(b).is_some() => 2,
        b if valid_block(b) => 7,
        _ => UNKNOWN,
    }
}

struct Samples<'a> {
    grid: &'a Grid,
    remaining: usize,
}

impl Samples<'_> {
    fn read(&mut self, p: Cell) -> Option<u8> {
        self.remaining = self.remaining.checked_sub(1)?;
        Some(absorption(self.grid.get(p)))
    }

    // Walk one monotone path backwards. With no interior absorption it
    // attains the distance lower bound, even with a weak listener cell.
    fn direct(&mut self, origin: Cell, mut p: Cell, available: u8) -> Option<Direct> {
        if p == origin {
            return Some(Direct::Exact(available));
        }
        let best = available.saturating_sub(self.read(p)?);
        if best == 0 {
            return Some(Direct::Exact(0));
        }
        for axis in [1, 0, 2] {
            while p[axis] != origin[axis] {
                p[axis] += (origin[axis] - p[axis]).signum();
                if p != origin && self.read(p)? != 0 {
                    return Some(Direct::Search);
                }
            }
        }
        Some(Direct::Exact(best))
    }
}

enum Direct {
    Exact(u8),
    Search,
}

/// Returns None for an oversized batch, never an order-dependent prefix.
/// The caller can debit the actual reads and check exhausted on each result.
pub(super) fn propagate(
    grid: &Grid,
    source: Position,
    strength: u8,
    listeners: &[Position],
    max_reads: usize,
) -> Option<Propagation> {
    if listeners.len() > MAX_LISTENERS {
        return None;
    }
    let limit = max_reads.min(MAX_READS);
    let mut samples = Samples {
        grid,
        remaining: limit,
    };
    let mut result = Propagation {
        source,
        arrivals: Vec::new(),
        reads: 0,
        exhausted: false,
        #[cfg(test)]
        peak_queue: 0,
    };
    if let Some(origin) = cell(source) {
        result.exhausted = result
            .collect(&mut samples, origin, strength.min(MAX_STRENGTH), listeners)
            .is_none();
    }
    result.reads = limit - samples.remaining;
    result.arrivals.sort_unstable_by_key(|a| a.0);
    Some(result)
}

impl Propagation {
    fn collect(
        &mut self,
        samples: &mut Samples<'_>,
        origin: Cell,
        strength: u8,
        listeners: &[Position],
    ) -> Option<()> {
        let mut targets: Vec<_> = listeners
            .iter()
            .copied()
            .filter_map(cell)
            .map(|p| (distance(origin, p), p))
            .filter(|&(d, _)| d < u32::from(strength))
            .collect();
        if targets.is_empty() {
            return Some(());
        }
        targets.sort_unstable();
        targets.dedup();
        let power = strength.saturating_sub(samples.read(origin)?);
        let mut pending = Vec::new();
        for (d, p) in targets {
            if d >= u32::from(power) {
                break;
            }
            match samples.direct(origin, p, power - d as u8)? {
                Direct::Exact(0) => (),
                Direct::Exact(value) => self.arrivals.push((p, value)),
                Direct::Search => pending.push(p),
            }
        }
        if !pending.is_empty() {
            self.spread(samples, origin, power, &pending)?;
        }
        Some(())
    }

    // Shared bucketed Dijkstra. Popping the strongest predecessor first
    // finalizes each neighbour on *discovery*: entering it always costs the
    // same from all faces. Even unknown cells are read at most once here.
    fn spread(
        &mut self,
        samples: &mut Samples<'_>,
        origin: Cell,
        power: u8,
        targets: &[Cell],
    ) -> Option<()> {
        const NEW: u8 = 0;
        const TARGET: u8 = 1;
        const SEEN: u8 = 2;
        let radius = i32::from(power) - 1;
        let side = 2 * radius + 1;
        let index = |p: Cell| {
            let [x, y, z] = std::array::from_fn(|i| p[i] - origin[i] + radius);
            (x + side * (y + side * z)) as usize
        };
        // At most 41³ bytes, allocated only if the direct probes failed.
        let mut state = vec![NEW; (side * side * side) as usize];
        let mut low = targets[0];
        let mut high = low;
        for &p in targets {
            state[index(p)] = TARGET;
            for i in 0..3 {
                low[i] = low[i].min(p[i]);
                high[i] = high[i].max(p[i]);
            }
        }
        let mut missing = targets.len();
        let mut buckets: [Vec<Cell>; MAX_STRENGTH as usize + 1] =
            std::array::from_fn(|_| Vec::new());
        buckets[power as usize].push(origin);
        state[index(origin)] = SEEN;
        #[cfg(test)]
        let mut queued = 1;
        #[cfg(test)]
        {
            self.peak_queue = 1;
        }
        // Each edge costs >= 1. Only nodes with >= 2 left expand, so
        // neighbours are inside the cube and total pushes <= MAX_CELLS.
        for level in (2..=power).rev() {
            while let Some(p) = buckets[level as usize].pop() {
                #[cfg(test)]
                {
                    queued -= 1;
                }
                for (axis, step) in [(0, -1), (0, 1), (1, -1), (1, 1), (2, -1), (2, 1)] {
                    let mut q = p;
                    q[axis] += step;
                    let old = std::mem::replace(&mut state[index(q)], SEEN);
                    if old == SEEN {
                        continue;
                    }
                    // Lower bound to every remaining listener. Later visits
                    // have no more power, so pruning is permanent.
                    let closest = std::array::from_fn(|i| q[i].clamp(low[i], high[i]));
                    if distance(q, closest) >= u32::from(level - 1) {
                        continue;
                    }
                    let value = (level - 1).saturating_sub(samples.read(q)?);
                    if value == 0 {
                        continue;
                    }
                    if old == TARGET {
                        self.arrivals.push((q, value));
                        missing -= 1;
                        if missing == 0 {
                            return Some(());
                        }
                    }
                    if value > 1 {
                        buckets[value as usize].push(q);
                        #[cfg(test)]
                        {
                            queued += 1;
                            self.peak_queue = self.peak_queue.max(queued);
                        }
                    }
                }
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::{FurnitureFacing, FurnitureKind, STONE, WORLD_HEIGHT, WORLD_LIMIT};

    fn field(grid: &Grid, source: Position, strength: u8, listeners: &[Position]) -> Propagation {
        let sound = propagate(grid, source, strength, listeners, usize::MAX).unwrap();
        assert!(!sound.exhausted);
        assert!(sound.reads <= MAX_READS && sound.peak_queue <= MAX_CELLS);
        sound
    }

    fn at(grid: &Grid, source: Position, strength: u8, target: Position) -> u8 {
        field(grid, source, strength, &[target])
            .heard_at(target)
            .map_or(0, |h| h.strength)
    }

    #[test]
    fn air_distance_strength_and_frozen_origin() {
        let grid = Grid::empty();
        let mut actor = [20.25, 20.5, 20.75];
        let emitted = actor;
        let near = [22., 20., 20.];
        let far = [26., 20., 20.];
        let farther = [27., 20., 20.];
        let sound = field(&grid, actor, 7, &[near, far, farther, actor]);
        actor[0] += 4.;
        assert_eq!(
            sound.heard_at(near),
            Some(Heard {
                source: emitted,
                strength: 5
            })
        );
        assert_eq!(sound.heard_at(actor), None);
        assert_eq!(sound.heard_at(emitted).unwrap().strength, 7);
        assert_eq!(sound.heard_at(far).unwrap().strength, 1);
        assert_eq!(sound.heard_at(farther), None);
        assert_eq!((sound.reads, sound.peak_queue), (9, 0));
        assert_eq!(at(&grid, emitted, 15, farther), 8);
        assert_eq!(at(&grid, emitted, 255, [40., 20., 20.]), 1);
        assert_eq!(at(&grid, emitted, 255, [41., 20., 20.]), 0);
    }

    #[test]
    fn openings_beat_wall_penetration_and_thickness_matters() {
        let mut grid = Grid::empty();
        let a = [18., 20., 20.];
        let b = [22., 20., 20.];
        assert_eq!(at(&grid, a, 21, b), 17);
        for x in 20..=21 {
            for y in 10..=30 {
                for z in 10..=30 {
                    grid.set([x, y, z], STONE);
                }
            }
            assert_eq!(at(&grid, a, 21, b), if x == 20 { 10 } else { 3 });
        }
        assert_eq!(at(&grid, a, 15, b), 0);
        for x in 20..=21 {
            grid.set([x, 20, 22], AIR);
        }
        assert_eq!(at(&grid, a, 21, b), 13);
        assert_eq!(at(&grid, b, 15, a), 7);
    }

    #[test]
    fn partial_solids_and_occupied_endpoints_absorb_once() {
        let mut grid = Grid::empty();
        let a = [4., 4., 4.];
        let b = [5., 4., 4.];
        for block in [
            WATER,
            LEAVES,
            CHEST,
            ROAD_STEP + 3,
            FurnitureKind::Shelf.block(FurnitureFacing::NegX),
        ] {
            grid.set([5, 4, 4], block);
            assert_eq!(at(&grid, a, 7, b), 4);
            assert_eq!(at(&grid, b, 7, a), 4);
            assert_eq!(at(&grid, b, 7, b), 5);
        }
        grid.set([5, 4, 4], STONE);
        assert_eq!(at(&grid, b, 7, a), 0);
    }

    #[test]
    fn negative_coordinates_vertical_shaft_and_corner_contact() {
        let mut grid = Grid::unknown();
        for x in [-16, 0] {
            for y in [0, 16] {
                assert!(grid.apply_chunk([x, y, -16], &[STONE; 4096]));
            }
        }
        let a = [-0.1, 14.9, -1.1];
        let b = [-0.1, 17.1, -1.1];
        for p in [
            [-1, 14, -2],
            [0, 15, -2],
            [0, 16, -2],
            [0, 17, -2],
            [-1, 17, -2],
        ] {
            grid.set(p, AIR);
        }
        assert_eq!(at(&grid, a, 7, b), 0);
        grid.set([0, 14, -2], AIR);
        assert_eq!(at(&grid, a, 7, b), 2);
        grid.set([-1, 15, -2], AIR);
        grid.set([-1, 16, -2], AIR);
        assert_eq!(at(&grid, a, 7, b), 4);
    }

    #[test]
    fn unknown_gap_and_world_edges_do_not_transmit_or_load() {
        let mut grid = Grid::unknown();
        for p in [
            [0, 0, 0],
            [32, 0, 0],
            [-WORLD_LIMIT, 0, 0],
            [WORLD_LIMIT - 16, WORLD_HEIGHT - 16, 0],
        ] {
            assert!(grid.apply_chunk(p, &[AIR; 4096]));
        }
        let before = grid.clone();
        let a = [15., 2., 2.];
        let b = [32., 2., 2.];
        assert_eq!(at(&grid, a, 21, b), 0);
        assert_eq!(at(&grid, a, 21, [16., 2., 2.]), 0);
        assert_eq!(at(&grid, [16., 2., 2.], 21, a), 0);
        for (inside, outside) in [
            ([0., 0., 0.], [0., -0.1, 0.]),
            ([-32768., 0., 0.], [-32769., 0., 0.]),
            ([32767., 127., 0.], [32768., 127., 0.]),
            ([32767., 127., 0.], [32767., 128., 0.]),
            ([0.; 3], [f32::NAN, 0., 0.]),
            ([0.; 3], [f32::INFINITY, 0., 0.]),
        ] {
            assert_eq!(at(&grid, inside, 21, inside), 21);
            assert_eq!(at(&grid, inside, 21, outside), 0);
            assert_eq!(at(&grid, outside, 21, inside), 0);
        }
        assert_eq!(before, grid);
        assert!(grid.apply_chunk([16, 0, 0], &[AIR; 4096]));
        assert_eq!(at(&grid, a, 21, b), 4);
    }

    #[test]
    fn silence_empty_far_and_oversized_batches() {
        let grid = Grid::empty();
        let a = [2.; 3];
        for (power, listeners) in [(0, &[a][..]), (21, &[]), (7, &[[9., 2., 2.]])] {
            let s = propagate(&grid, a, power, listeners, 0).unwrap();
            assert_eq!(s.reads, 0);
            assert!(!s.exhausted && s.arrivals.is_empty());
        }
        assert!(propagate(&grid, a, 7, &[a; MAX_LISTENERS + 1], MAX_READS).is_none());
        assert_eq!(field(&grid, a, 7, &[a; MAX_LISTENERS]).reads, 1);
    }

    #[test]
    fn every_budget_is_order_independent_and_never_overreports() {
        let mut grid = Grid::empty();
        let a = [8.; 3];
        grid.set([9, 8, 8], STONE);
        grid.set([8, 8, 7], STONE);
        let mut listeners = [
            [10., 8., 8.],
            [8., 8., 6.],
            [10., 8., 8.],
            [7., 8., 8.],
            [8., 8., 5.],
        ];
        let full = field(&grid, a, 7, &listeners);
        assert!(full.peak_queue > 0);
        assert_eq!(full.arrivals.len(), 4);
        for budget in 0..=full.reads {
            let first = propagate(&grid, a, 7, &listeners, budget).unwrap();
            listeners.reverse();
            let second = propagate(&grid, a, 7, &listeners, budget).unwrap();
            assert_eq!(first.reads, budget);
            assert_eq!(first.exhausted, budget < full.reads);
            assert_eq!(first.arrivals, second.arrivals);
            assert_eq!(first.peak_queue, second.peak_queue);
            for p in listeners {
                if let Some(heard) = first.heard_at(p) {
                    assert_eq!(Some(heard), full.heard_at(p));
                }
            }
            if budget == 2 {
                assert_eq!(first.arrivals, vec![([7, 8, 8], 6)]);
            }
        }
    }
}
