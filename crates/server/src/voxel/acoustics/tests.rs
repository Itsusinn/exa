use super::*;
use exa_protocol::{
    FurnitureFacing, FurnitureKind, AIR, CHEST, LEAVES, ROAD_STEP, STONE, WATER, WORLD_HEIGHT,
    WORLD_LIMIT,
};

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

#[test]
fn direct_probes_share_cells_and_skip_absorbed_paths() {
    let mut grid = Grid::empty();
    grid.set([8; 3], WATER);
    grid.set([9, 8, 8], CHEST);
    grid.set([10, 8, 8], STONE);
    let source = [8.25; 3];
    let ears = [
        [10., 8., 8.],
        [8.5; 3],
        [9., 8., 8.],
        [9.5, 8., 8.],
        [14., 8., 8.],
    ];
    // Water leaves six units. The stone endpoint absorbs all four
    // remaining units before the chest in front of it needs another read.
    let sound = propagate(&grid, source, 8, &ears, 3).unwrap();
    assert_eq!(
        (sound.reads, sound.exhausted, sound.peak_queue),
        (3, false, 0)
    );
    assert_eq!(sound.arrivals, [([8; 3], 6), ([9, 8, 8], 3)]);
    assert_eq!(sound.heard_at(ears[2]), sound.heard_at(ears[3]));
    assert_eq!(sound.heard_at(source), sound.heard_at(ears[1]));
    let short = propagate(&grid, source, 8, &ears, 2).unwrap();
    assert_eq!(
        (short.reads, short.exhausted, short.peak_queue),
        (2, true, 0)
    );
    assert_eq!(short.arrivals, sound.arrivals);
}

#[test]
fn sealed_source_finishes_on_the_last_permitted_read() {
    let mut grid = Grid::unknown();
    assert!(grid.apply_chunk([0; 3], &[STONE; 4096]));
    grid.set([8; 3], AIR);
    grid.set([10, 8, 8], AIR);
    // Three direct reads, then all six faces block the wave.
    for (budget, exhausted) in [(8, true), (9, false)] {
        let sound = propagate(&grid, [8.; 3], 7, &[[10., 8., 8.]], budget).unwrap();
        assert_eq!((sound.reads, sound.exhausted), (budget, exhausted));
        assert!(sound.arrivals.is_empty());
        assert_eq!(sound.peak_queue, 1);
    }
}

#[test]
fn shared_detour_preserves_bucket_order_and_stops_at_last_listener() {
    let mut grid = Grid::unknown();
    assert!(grid.apply_chunk([0; 3], &[STONE; 4096]));
    grid.set([8; 3], AIR);
    for x in 7..=9 {
        grid.set([x, 9, 8], AIR);
    }
    grid.set([7, 10, 8], WATER);
    grid.set([9, 10, 8], LEAVES);
    let ears = [[7., 10., 8.], [9., 10., 8.], [7.5, 10., 8.]];
    // Each path goes up, across, then up into a weak absorber. The direct
    // probes descend into stone and cost seven reads including the origin.
    // Six faces and five at the fork put both arms in the same bucket.
    // LIFO pops +X first. The second new face on each arm is its listener.
    for budget in 0..=24 {
        let sound = propagate(&grid, [8.; 3], 6, &ears, budget).unwrap();
        assert_eq!((sound.reads, sound.exhausted), (budget, budget < 24));
        assert_eq!(
            sound.peak_queue,
            match budget {
                0..=6 => 0,
                7..=14 => 1,
                _ => 2,
            }
        );
        let expected: &[(Cell, u8)] = match budget {
            0..=19 => &[],
            20..=23 => &[([9, 10, 8], 1)],
            _ => &[([7, 10, 8], 1), ([9, 10, 8], 1)],
        };
        assert_eq!(sound.arrivals, expected, "budget {budget}");
    }
}
