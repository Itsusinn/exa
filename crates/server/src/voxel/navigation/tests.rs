use super::search::{MAX_NODES, MAX_WAYPOINTS};
use super::*;
use exa_protocol::{
    Body, Equipment, EquipmentKind, FurnitureFacing, FurnitureKind, PlayerInput, AIR, GRAVEL,
    PLANK, ROAD_LANDING, ROAD_STEP, STONE, WATER,
};
use exa_simulation::{distance, overlaps_grid, step_in_grid};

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

#[test]
fn endpoint_validation_precedes_zero_budget_but_anchoring_and_range_follow_it() {
    let grid = floor(1, 1, 1, 1);
    let start = [1.5, 1., 1.5];
    let unsupported = [2.5, 1., 1.5];
    let far = [22.5, 1., 1.5];
    let unknown = [-0.5, 1., 1.5];
    for (from, target, failure) in [
        ([f32::NAN; 3], start, Failure::InvalidEndpoint),
        (start, [f32::INFINITY; 3], Failure::InvalidEndpoint),
        (start, unknown, Failure::InvalidEndpoint),
        (unsupported, start, Failure::Exhausted),
        (start, far, Failure::Exhausted),
        (start, start, Failure::Exhausted),
    ] {
        for goal in [Goal::At(target), Goal::Approach(target)] {
            let search = find_path(&grid, from, goal, 0);
            assert_eq!(search.route, Err(failure));
            assert_eq!(search.work, Work::default());
        }
    }
    assert_eq!(
        find_path(&grid, unsupported, Goal::At(far), 1).route,
        Err(Failure::InvalidEndpoint)
    );
}

#[test]
fn equal_scores_prefer_xyz_and_a_shorter_arrival_replaces_the_parent() {
    let mut grid = floor(1, 5, 1, 5);
    grid.set([4, 1, 5], STONE);
    let start = [1.5, 1., 1.5];
    let end = Goal::At([5.5, 1., 5.5]);
    // The first step along Z wins the tie despite X being enqueued first.
    // (3, 4) is first reached via (3, 5), then improved through (2, 4).
    let search = find_path(&grid, start, end, 11);
    assert_eq!(
        search.route,
        Ok(vec![
            [1.5, 1., 2.5],
            [1.5, 1., 3.5],
            [1.5, 1., 4.5],
            [2.5, 1., 4.5],
            [3.5, 1., 4.5],
            [4.5, 1., 4.5],
            [5.5, 1., 4.5],
            [5.5, 1., 5.5],
        ])
    );
    assert_eq!(
        search.work,
        Work {
            expanded: 11,
            checked: 44,
            discovered: 18,
            peak_queue: 8
        }
    );
    assert_eq!(
        find_path(&grid, start, end, 10).route,
        Err(Failure::Exhausted)
    );

    // With both exits sealed, stale entries must drain without spending budget.
    grid.set([5, 1, 4], STONE);
    let search = find_path(&grid, start, end, 22);
    assert_eq!(search.route, Err(Failure::NoRoute));
    assert_eq!(
        search.work,
        Work {
            expanded: 22,
            checked: 88,
            discovered: 22,
            peak_queue: 10
        }
    );
}

#[test]
fn negative_cells_round_the_target_to_the_nearest_half_level() {
    let mut grid = Grid::unknown();
    assert!(grid.apply_chunk([-16, 0, -16], &[AIR; 4096]));
    grid.set([-3, 0, -2], STONE);
    grid.set([-2, 1, -2], ROAD_LANDING);
    let start = [-2.5, 1., -1.5];
    let tread = [-1.5, 1.5, -1.5];
    let goal = Goal::At([-1.01, 1.25, -1.01]);
    assert_eq!(find_path(&grid, start, goal, 1).route, Ok(vec![tread]));
    assert!(segment_clear(&grid, start, tread));
    assert!(!segment_clear(&grid, start, [-1.01, 1.25, -1.01]));
    assert_eq!(
        find_path(&grid, start, Goal::At([-1.01, 1.249, -1.01]), 2).route,
        Err(Failure::NoRoute)
    );
}

#[test]
fn recentering_counts_toward_the_waypoint_limit() {
    let mut grid = Grid::empty();
    for x in [1, 3, 5, 7, 9] {
        for z in 1..=15 {
            grid.set([x, 0, z], STONE);
        }
    }
    for (x, z) in [(2, 15), (4, 1), (6, 15), (8, 1)] {
        grid.set([x, 0, z], STONE);
    }
    // Four 14-cell runs and eight lateral steps reach the goal exactly.
    let goal = Goal::At([9.5, 1., 1.5]);
    let centered = find_path(&grid, [1.5, 1., 1.5], goal, MAX_EXPANSIONS);
    assert_eq!(centered.route.unwrap().len(), MAX_WAYPOINTS);
    assert_eq!(centered.work.expanded, MAX_WAYPOINTS);
    let offset = find_path(&grid, [1.6, 1., 1.5], goal, MAX_EXPANSIONS);
    assert_eq!(offset.route, Err(Failure::Exhausted));
    assert_eq!(offset.work, centered.work);
}

#[test]
fn discovery_limit_stops_in_the_middle_of_an_expansion() {
    // Reach the crossbar at z=1 before entering any southbound lane.
    // A step west into a side lane costs extra, leaving those cells queued.
    let mut grid = floor(1, 21, 1, 1);
    for z in 2..=21 {
        grid.set([1, 0, z], STONE);
    }
    for x in (3..=21).step_by(3) {
        for z in 2..=41 {
            grid.set([x, 0, z], STONE);
            if x > 3 && z > 2 {
                grid.set([x - 1, 0, z], STONE);
            }
        }
    }
    grid.set([21, 0, 41], AIR);
    let search = find_path(
        &grid,
        [1.5, 1., 21.5],
        Goal::At([21.5, 1., 41.5]),
        MAX_EXPANSIONS,
    );
    assert_eq!(search.route, Err(Failure::Exhausted));
    assert_eq!(
        search.work,
        Work {
            expanded: 300,
            checked: 1198,
            discovered: MAX_NODES,
            peak_queue: 213,
        }
    );
}
