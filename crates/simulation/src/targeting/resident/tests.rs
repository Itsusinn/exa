use super::{actor_bounds, Sight, LOCAL_LIMIT};
use crate::{
    equipment::CollisionBox, grid::Grid, vehicle::VehiclePose, EYE_HEIGHT, HEIGHT, RADIUS,
};
use exa_model::{
    block::{AIR, STONE, WATER},
    furniture::{FurnitureFacing, FurnitureKind},
    Equipment, EquipmentKind, WORLD_LIMIT,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const PLAYER: [f32; 3] = [9.5, 1., 10.5];
const TARGET: [f32; 3] = [9.5, 1., 7.5];
const VISITORS: &[(u32, [f32; 3])] = &[(7, PLAYER)];

fn query(grid: &Grid) -> Sight<'_> {
    Sight::new(grid, TARGET, VISITORS, &[], &[]).unwrap()
}

fn pipe(grid: &mut Grid, origin: [i32; 3], axis: u8) {
    grid.equipment.insert(
        1,
        Equipment {
            id: 1,
            revision: 0,
            kind: EquipmentKind::Pipe,
            origin,
            axis,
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
        },
    );
}

#[test]
fn greeting_ignores_view_but_aim_requires_first_body_contact() {
    let grid = Grid::empty();
    let sight = query(&grid);
    assert!(sight.visible(7));
    assert!(!sight.visible(8));
    assert_eq!(sight.target_distance(8, 0., 0.), None);
    for yaw in [0., TAU, -TAU] {
        let hit = sight.target_distance(7, yaw, 0.).unwrap();
        assert!((hit - (3. - RADIUS)).abs() < 1e-5);
    }
    for (yaw, pitch) in [(PI, 0.), (0.12, 0.), (0., 0.1), (0., -0.6)] {
        assert_eq!(sight.target_distance(7, yaw, pitch), None);
    }
    let hit = sight.target_distance(7, 0., -0.5).unwrap();
    assert!(hit > 3. && (hit * 0.5_f32.cos() - (3. - RADIUS)).abs() < 1e-5);
    let reverse = Sight::new(&grid, PLAYER, &[(7, TARGET)], &[], &[]).unwrap();
    assert!(reverse.target_distance(7, PI, 0.).is_some());
    assert_eq!(reverse.target_distance(7, 0., 0.), None);
    let raised = Sight::new(&grid, [9.5, 2., 8.], VISITORS, &[], &[]).unwrap();
    assert!(raised.target_distance(7, 0., 0.3).is_some());
    assert_eq!(raised.target_distance(7, 0., -0.3), None);
}

#[test]
fn three_dimensional_feet_limit_contact_gap_and_full_vertical_extent() {
    let grid = Grid::empty();
    let check = |target| Sight::new(&grid, target, VISITORS, &[], &[]).unwrap();
    for z in [7.497, 7.5, 9.91] {
        assert!(check([9.5, 1., z]).target_distance(7, 0., 0.).is_some());
    }
    for target in [[9.5, 1., 7.495], [9.5, 1.2, 7.5], [9.5, 1., 9.93], PLAYER] {
        assert!(!check(target).visible(7));
        assert_eq!(check(target).target_distance(7, 0., 0.), None);
    }
    for y in [1. + EYE_HEIGHT - 0.0005, 1. + EYE_HEIGHT - HEIGHT + 0.0005] {
        assert!(check([9.5, y, 8.5]).target_distance(7, 0., 0.).is_some());
    }
}

#[test]
fn same_ray_requires_the_front_resident_and_excludes_only_the_viewer() {
    let grid = Grid::empty();
    let near = [9.5, 1., 9.];
    let front = Sight::new(&grid, near, VISITORS, &[TARGET], &[]).unwrap();
    assert!(front.target_distance(7, 0., 0.).unwrap() < 1.5);
    let bodies = [near];
    let back = Sight::new(&grid, TARGET, VISITORS, &bodies, &[]).unwrap();
    assert!(!back.visible(7));
    assert_eq!(back.target_distance(7, 0., 0.), None);
    let players = [(7, PLAYER), (8, near)];
    let other = Sight::new(&grid, TARGET, &players, &[], &[]).unwrap();
    assert!(!other.visible(7));
    assert_eq!(other.target_distance(7, 0., 0.), None);
    assert!(other.target_distance(8, 0., 0.).is_some());
}

#[test]
fn eyes_and_crosshair_must_both_clear_other_bodies() {
    let grid = Grid::empty();
    for (y, visible) in [(0., true), (2.1, false)] {
        let bodies = [[9.5, y, 8.5]];
        let sight = Sight::new(&grid, TARGET, VISITORS, &bodies, &[]).unwrap();
        assert_eq!(sight.visible(7), visible);
        assert_eq!(sight.target_distance(7, 0., -0.43), None);
    }
    assert!(query(&grid).target_distance(7, 0., -0.43).is_some());
}

#[test]
fn low_wall_eye_wall_water_and_edits_recompute_without_a_tick() {
    let mut grid = Grid::empty();
    for (low, high, visible, aimed) in [
        (AIR, AIR, true, true),
        (STONE, AIR, true, false),
        (AIR, STONE, false, false),
        (WATER, WATER, true, true),
        (AIR, AIR, true, true),
    ] {
        grid.set([9, 1, 8], low);
        grid.set([9, 2, 8], high);
        let sight = query(&grid);
        assert_eq!(sight.visible(7), visible);
        assert_eq!(sight.target_distance(7, 0., -0.43).is_some(), aimed);
    }
    grid.set([9, 1, 10], STONE);
    assert!(!query(&grid).visible(7));
    grid.set([9, 1, 10], AIR);
    grid.set([9, 1, 7], STONE);
    assert_eq!(query(&grid).target_distance(7, 0., 0.), None);
}

#[test]
fn furniture_and_pipe_shapes_leave_real_gaps() {
    let mut grid = Grid::empty();
    let cell = [9, 2, 8];
    grid.set(cell, FurnitureKind::Table.block(FurnitureFacing::PosZ));
    assert!(query(&grid).target_distance(7, 0., 0.).is_some());
    grid.set(cell, FurnitureKind::Cabinet.block(FurnitureFacing::PosZ));
    assert_eq!(query(&grid).target_distance(7, 0., 0.), None);
    grid.set(cell, AIR);
    pipe(&mut grid, cell, 1);
    assert!(!query(&grid).visible(7));
    let visitors = [(7, [9.1, 1., 10.5])];
    let gap = Sight::new(&grid, [9.1, 1., 7.5], &visitors, &[], &[]).unwrap();
    assert!(gap.target_distance(7, 0., 0.).is_some());
    pipe(&mut grid, [9, 1, 8], 1);
    assert!(query(&grid).visible(7));
    assert_eq!(query(&grid).target_distance(7, 0., -0.43), None);
}

#[test]
fn chassis_below_eyes_blocks_a_low_shot_and_driver_blocks_both() {
    let grid = Grid::empty();
    let pose = VehiclePose::new([9.5, 1., 9.], 0.).unwrap();
    for seated in [false, true, false] {
        let boxes: Vec<_> = pose.occupancy(seated).collect();
        let sight = Sight::new(&grid, TARGET, VISITORS, &[], &boxes).unwrap();
        assert_eq!(sight.visible(7), !seated);
        assert_eq!(sight.target_distance(7, 0., 0.).is_some(), !seated);
        assert_eq!(sight.target_distance(7, 0., -0.43), None);
    }
}

#[test]
fn exact_ties_on_the_top_front_edge_lose_to_every_obstacle_kind() {
    let mut grid = Grid::empty();
    // The resident's eye is lower than the horizontal ray. Only the crosshair
    // touches a blocker starting precisely at the resident's top front edge.
    let check = |map: &Grid, top: f32, others: &[[f32; 3]], vehicles: &[CollisionBox]| {
        let visitors = [(7, [9.5, top - EYE_HEIGHT, 10.5])];
        let target = [9.5, top - HEIGHT, 8. - RADIUS];
        assert_eq!(actor_bounds(target).max[2], 8.);
        let sight = Sight::new(map, target, &visitors, others, vehicles).unwrap();
        assert!(sight.visible(7));
        sight.target_distance(7, 0., 0.)
    };
    assert_eq!(check(&grid, 2., &[], &[]), Some(2.5));
    assert_eq!(check(&grid, 2., &[[9.5, 2., 8. - RADIUS]], &[]), None);
    let pose = VehiclePose::new([9.5, 2., 6.9], 0.).unwrap();
    assert_eq!(pose.bounds().max[2], 8.);
    assert_eq!(check(&grid, 2., &[], &[pose.bounds()]), None);
    grid.set([9, 2, 7], STONE);
    assert_eq!(check(&grid, 2., &[], &[]), None);
    grid.set([9, 2, 7], AIR);
    assert_eq!(check(&grid, 2.375, &[], &[]), Some(2.5));
    pipe(&mut grid, [9, 2, 7], 2);
    assert_eq!(check(&grid, 2.375, &[], &[]), None);
}

#[test]
fn unknown_section_at_exact_contact_and_negative_column_reload() {
    let mut grid = Grid::unknown();
    for origin in [[0, 0, 0], [0, 16, 0], [0, 0, -16]] {
        assert!(grid.apply_chunk(origin, &[AIR; 4096]));
    }
    let visitors = [(7, [9.5, 16. - EYE_HEIGHT, 2.5])];
    let target = [9.5, 16. - HEIGHT, -RADIUS];
    let hit = |map: &Grid| {
        let sight = Sight::new(map, target, &visitors, &[], &[]).unwrap();
        assert!(sight.visible(7));
        sight.target_distance(7, 0., 0.)
    };
    assert_eq!(hit(&grid), None);
    assert!(grid.apply_chunk([0, 16, -16], &[AIR; 4096]));
    assert_eq!(hit(&grid), Some(2.5));
    grid.unload_column([0, -1]);
    let unloaded = Sight::new(&grid, target, &visitors, &[], &[]).unwrap();
    assert!(!unloaded.visible(7));
    assert_eq!(unloaded.target_distance(7, 0., 0.), None);
    for x in [-32, -16] {
        assert!(grid.apply_chunk([x, 0, -16], &[AIR; 4096]));
    }
    let west = [(7, [-17.5, 1., -7.5])];
    let east = [-14.5, 1., -7.5];
    let across = Sight::new(&grid, east, &west, &[], &[]).unwrap();
    assert!(across.target_distance(7, FRAC_PI_2, 0.).is_some());
    assert_eq!(across.target_distance(7, -FRAC_PI_2, 0.), None);
}

#[test]
fn invalid_view_pose_and_malformed_local_data_fail_closed() {
    let grid = Grid::empty();
    for angle in [
        f32::NAN,
        f32::INFINITY,
        -f32::INFINITY,
        TAU + 0.01,
        -TAU - 0.01,
    ] {
        assert_eq!(query(&grid).target_distance(7, angle, 0.), None);
        assert_eq!(query(&grid).target_distance(7, 0., angle), None);
    }
    for pitch in [-1.501, 1.501] {
        assert_eq!(query(&grid).target_distance(7, 0., pitch), None);
    }
    for bad in [
        [f32::NAN; 3],
        [1., -0.01, 1.],
        [WORLD_LIMIT as f32, 1., 1.],
        [1., 1., f32::INFINITY],
    ] {
        assert!(Sight::new(&grid, bad, VISITORS, &[], &[]).is_none());
        assert!(Sight::new(&grid, TARGET, &[(7, bad)], &[], &[]).is_none());
        assert!(Sight::new(&grid, TARGET, VISITORS, &[bad], &[]).is_none());
    }
    for id in [0, 7, 0x8000_0000] {
        assert!(Sight::new(&grid, TARGET, &[(7, PLAYER), (id, PLAYER)], &[], &[]).is_none());
    }
    for max in [[1.; 3], [0.; 3], [f32::INFINITY; 3], [f32::NAN; 3]] {
        let bad = CollisionBox { min: [1.; 3], max };
        assert!(Sight::new(&grid, TARGET, VISITORS, &[], &[bad]).is_none());
    }
}

#[test]
fn each_local_budget_is_independent_and_never_silently_truncated() {
    let grid = Grid::empty();
    let players: Vec<_> = (1..=LOCAL_LIMIT + 1)
        .map(|id| (id as u32, [24., 1., 24.]))
        .collect();
    let others = [[25., 1., 25.]; LOCAL_LIMIT + 1];
    let boxes = [VehiclePose::new([27., 1., 27.], 0.).unwrap().bounds(); LOCAL_LIMIT + 1];
    assert!(Sight::new(
        &grid,
        TARGET,
        &players[..LOCAL_LIMIT],
        &others[..LOCAL_LIMIT],
        &boxes[..LOCAL_LIMIT]
    )
    .is_some());
    assert!(Sight::new(&grid, TARGET, &players, &[], &[]).is_none());
    assert!(Sight::new(&grid, TARGET, VISITORS, &others, &[]).is_none());
    assert!(Sight::new(&grid, TARGET, VISITORS, &[], &boxes).is_none());
}
