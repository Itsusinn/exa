use super::*;
use exa_model::{
    block::{AIR, GRAVEL, PLANK, ROAD_LANDING, ROAD_STEP, STONE, WATER},
    furniture::{FurnitureFacing, FurnitureKind},
    Equipment, EquipmentKind,
};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

fn road() -> Grid {
    let mut map = Grid::unknown();
    for x in [-16, 0] {
        for z in [-16, 0] {
            assert!(map.apply_chunk([x, 0, z], &[AIR; 4096]));
        }
    }
    for x in -5..=5 {
        for z in -6..=6 {
            map.set([x, 3, z], GRAVEL);
        }
    }
    map
}

fn local(map: &Grid) -> Neighborhood<'_> {
    Neighborhood {
        map,
        actors: &[],
        vehicles: &[],
    }
}

fn parked() -> VehiclePose {
    VehiclePose::new([0.5, 4., 0.5], 0.).unwrap()
}

fn cable(map: &mut Grid, origin: [i32; 3]) {
    let kind = EquipmentKind::Cable;
    map.equipment.insert(
        1,
        Equipment {
            id: 1,
            revision: 0,
            kind,
            origin,
            axis: 0,
            contents: vec![],
            internal_energy_j: 0.,
            enabled: false,
            unit_enabled: false,
            utility: kind.initial_utility(),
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
fn frame_and_mounts_follow_player_yaw_at_every_heading() {
    let mut map = road();
    for z in -5..=5 {
        for x in [-2, 2] {
            map.set([x, 4, z], STONE);
        }
    }
    let p = parked();
    assert_eq!(p.forward(), [0., 0., -1.]);
    assert_eq!(p.occupancy(false).count(), 1);
    assert_eq!(p.occupancy(true).count(), 2);
    let east = VehiclePose::new(p.position(), FRAC_PI_2).unwrap();
    assert!((east.forward()[0] - 1.).abs() < 1e-5);
    assert!(east.world_point(mount(VehicleSlot::FrontAxle))[0] > p.position()[0]);
    assert!(east.world_point(mount(VehicleSlot::RearAxle))[0] < p.position()[0]);
    let mut current = p;
    for n in 1..=72 {
        let yaw = TAU * (n as f32 / 72.);
        current = local(&map)
            .try_step(current, [0.5, 0.5], yaw, true)
            .unwrap();
        for slot in VehicleSlot::ALL {
            let point = current.world_point(mount(slot));
            assert!(current.bounds().contains(point));
            if slot == VehicleSlot::Seat {
                assert_eq!(point, current.driver_feet());
            }
        }
    }
    local(&map)
        .try_step(current, [0.5, 0.5], 0.01, false)
        .unwrap();
}

#[test]
fn rejects_invalid_values_edges_and_unloaded_corner() {
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, TAU + 0.01] {
        assert_eq!(
            VehiclePose::new(parked().position(), v),
            Err(Blocked::InvalidPose)
        );
        if !v.is_finite() {
            assert_eq!(VehiclePose::new([0., v, 0.], 0.), Err(Blocked::InvalidPose));
        }
    }
    for x in [WORLD_LIMIT as f32 - 0.1, -32768., f32::MAX] {
        assert_eq!(
            VehiclePose::new([x, 1., 0.], 0.),
            Err(Blocked::OutsideWorld)
        );
    }
    assert_eq!(
        VehiclePose::new([0., 127., 0.], 0.),
        Err(Blocked::OutsideWorld)
    );
    let mut map = road();
    map.unload_column([-1, -1]);
    assert_eq!(local(&map).check(parked(), false), Err(Blocked::Unknown));
    assert_eq!(
        local(&map).try_step(parked(), [0.5, 1.], 0., true),
        Err(Blocked::StepTooLarge)
    );
    assert_eq!(
        local(&map).try_step(parked(), [0.5, 0.5], PI, true),
        Err(Blocked::StepTooLarge)
    );
}

#[test]
fn dry_all_the_way_to_the_edge_or_no_support() {
    let mut map = road();
    let p = parked();
    map.set([-1, 3, -1], AIR);
    assert_eq!(local(&map).check(p, false), Err(Blocked::Unsupported));
    map.set([-1, 3, -1], WATER);
    assert_eq!(local(&map).check(p, false), Err(Blocked::Water));
    map.set([-1, 4, -1], PLANK);
    assert_eq!(local(&map).check(p, false), Err(Blocked::Riser));
    map.set([-1, 4, -1], AIR);
    map.set([-1, 3, -1], PLANK);
    let floating = VehiclePose::new([0.5, 4.5, 0.5], 0.).unwrap();
    assert_eq!(
        local(&map).check(floating, false),
        Err(Blocked::Unsupported)
    );
    assert_eq!(local(&map).settle(floating, false), Ok(p));
    map.set([0, 4, 0], WATER);
    assert_eq!(local(&map).check(p, false), Err(Blocked::Water));
}

fn stairs(step: u8, upper: u8, along_x: bool) -> Grid {
    let mut map = road();
    for lateral in -1..=1 {
        for forward in -5..=5 {
            let (x, z) = if along_x {
                (forward, lateral)
            } else {
                (lateral, forward)
            };
            if forward < -1 {
                map.set([x, 3, z], WATER);
                map.set([x, 4, z], upper);
            } else if forward == -1 {
                map.set([x, 4, z], step);
            }
        }
    }
    map
}

fn traverse(map: &Grid, along_x: bool) -> Result<Vec<f32>, Blocked> {
    let yaw = if along_x { -FRAC_PI_2 } else { 0. };
    let path = |i: i32| {
        let d = i as f32 / 8.;
        if along_x {
            [d, 0.5]
        } else {
            [0.5, d]
        }
    };
    let [x, z] = path(28);
    let mut p = VehiclePose::new([x, 4., z], yaw)?;
    let mut levels = vec![4.];
    for i in (-28..28).rev().chain(-27..=28) {
        p = local(map).try_step(p, path(i), yaw, true)?;
        local(map).check(p, true)?;
        let height = p.position()[1];
        if levels.last() != Some(&height) {
            levels.push(height);
        }
    }
    Ok(levels)
}

#[test]
fn bidirectional_small_steps_across_negative_columns_and_bridge() {
    for (step, upper, along_x) in [
        (ROAD_STEP + 2, GRAVEL, false),
        (ROAD_STEP + 1, PLANK, true),
        (ROAD_LANDING, PLANK, false),
    ] {
        let map = stairs(step, upper, along_x);
        assert_eq!(traverse(&map, along_x).unwrap(), [4., 4.5, 5., 4.5, 4.]);
    }
}

#[test]
fn missing_reversed_or_partial_tread_and_nonroad_upper_are_walls() {
    for (step, upper) in [(AIR, GRAVEL), (ROAD_STEP, PLANK), (ROAD_STEP + 2, STONE)] {
        assert!(traverse(&stairs(step, upper, false), false).is_err());
    }
    let mut map = stairs(ROAD_STEP + 2, GRAVEL, false);
    map.set([1, 4, -1], AIR);
    assert_eq!(traverse(&map, false), Err(Blocked::Riser));
}

#[test]
fn cannot_lift_through_ceiling_at_departure() {
    let mut map = stairs(ROAD_STEP + 2, GRAVEL, false);
    // Moving from 4.5 to 5.0 raises the rear end before it leaves z=1.
    let from = VehiclePose::new([0.5, 4.5, 0.125], 0.).unwrap();
    let to = VehiclePose::new([0.5, 5., -0.125], 0.).unwrap();
    map.set([0, 6, 1], STONE);
    let near = local(&map);
    near.check(from, false).unwrap();
    near.check(to, false).unwrap();
    assert!(near.try_step(from, [0.5, -0.125], 0., false).is_err());
}

#[test]
fn driver_needs_extra_headroom_and_entities_use_full_width() {
    let mut map = road();
    let p = parked();
    map.set([0, 6, 0], STONE);
    local(&map).check(p, false).unwrap();
    assert_eq!(local(&map).check(p, true), Err(Blocked::Terrain));
    assert!(local(&map).access(p, [1.55, 4., 0.5]).is_err());
    map.set([0, 6, 0], AIR);
    map.set(
        [0, 5, 0],
        FurnitureKind::Cabinet.block(FurnitureFacing::PosZ),
    );
    assert_eq!(local(&map).check(p, false), Err(Blocked::Terrain));
    map.set([0, 5, 0], AIR);
    let near = Neighborhood {
        actors: &[[1.45, 4., 0.5]],
        ..local(&map)
    };
    assert_eq!(near.check(p, false), Err(Blocked::Actor));
    let other = VehiclePose::new([1.85, 4., 0.5], 0.).unwrap();
    let cars = [other.bounds()];
    let near = Neighborhood {
        vehicles: &cars,
        ..local(&map)
    };
    assert_eq!(near.check(p, false), Err(Blocked::Vehicle));
}

#[test]
fn industrial_shapes_and_swept_rotation_do_not_trap_a_bystander() {
    let mut map = road();
    cable(&mut map, [1, 4, 0]);
    local(&map).check(parked(), true).unwrap();
    assert_eq!(
        local(&map).try_step(parked(), [0.6, 0.5], 0., true),
        Err(Blocked::Equipment)
    );
    map.equipment.clear();
    let extreme = LENGTH.atan2(WIDTH);
    let a = VehiclePose::new(parked().position(), extreme - 0.09).unwrap();
    let b = VehiclePose::new(parked().position(), extreme + 0.09).unwrap();
    let near = Neighborhood {
        actors: &[[2.091, 4., 0.5]],
        ..local(&map)
    };
    near.check(a, true).unwrap();
    near.check(b, true).unwrap();
    assert_eq!(
        near.try_step(a, [0.5, 0.5], b.yaw(), true),
        Err(Blocked::Actor)
    );
}

#[test]
fn aimed_distance_uses_oriented_frame_and_rejects_occlusion_and_bad_input() {
    let mut map = road();
    let feet = [0.5, 3., 4.5];
    let p = parked();
    let distance = local(&map).target_distance(p, feet, 0., 0.).unwrap();
    assert!((distance - 2.9).abs() < 1e-5);
    let diagonal = VehiclePose::new(p.position(), FRAC_PI_4).unwrap();
    assert!(diagonal.ray_distance(feet, 0., 0.).unwrap() > distance);
    assert!(p.ray_distance([0.5, 3., 6.5], 0., 0.).is_none());
    assert!(p.ray_distance(feet, PI, 0.).is_none());
    assert!(p.ray_distance(feet, f32::NAN, 0.).is_none());
    assert!(p.ray_distance(feet, 0., 1.51).is_none());
    assert!(p.ray_distance([f32::NAN, 1., 0.], 0., 0.).is_none());
    let actors = [[0.5, 4., 3.]];
    let near = Neighborhood {
        actors: &actors,
        ..local(&map)
    };
    assert_eq!(near.target_distance(p, feet, 0., 0.), None);
    let cars = [VehiclePose::new([0.5, 4., 3.], 0.).unwrap().bounds()];
    let near = Neighborhood {
        vehicles: &cars,
        ..local(&map)
    };
    assert_eq!(near.target_distance(p, feet, 0., 0.), None);
    for block in [STONE, 255, WATER] {
        map.set([0, 4, 2], block);
        assert_eq!(local(&map).target_distance(p, feet, 0., 0.), None);
    }
    map.set([0, 4, 2], ROAD_LANDING);
    assert_eq!(local(&map).target_distance(p, feet, 0., 0.), Some(distance));
    cable(&mut map, [0, 4, 2]);
    assert_eq!(local(&map).target_distance(p, feet, 0., 0.), None);
}

#[test]
fn boarding_and_exit_require_a_clear_corridor_not_just_clear_endpoints() {
    let mut map = road();
    let p = parked();
    let right = local(&map).exit(p).unwrap();
    assert!(right[0] > 1.5);
    local(&map).access(p, right).unwrap();
    assert_eq!(local(&map).access(p, p.position()), Err(Blocked::Vehicle));
    assert_eq!(local(&map).access(p, [3., 4., 0.5]), Err(Blocked::NoExit));
    assert_eq!(
        local(&map).access(p, [1.55, 4.1, 0.5]),
        Err(Blocked::Unsupported)
    );
    let beyond = [2.25, 4., 0.5];
    local(&map).access(p, beyond).unwrap();
    cable(&mut map, [1, 4, 0]);
    assert!(!crate::overlaps_grid(beyond, &map));
    assert_eq!(local(&map).access(p, beyond), Err(Blocked::Equipment));
    assert!(local(&map).exit(p).unwrap()[0] < 0.);
}

#[test]
fn all_four_exits_can_be_blocked_and_revalidated_after_changes() {
    let mut map = road();
    let p = parked();
    let right = local(&map).exit(p).unwrap();
    let offset = VehiclePose::new([0.2, 4., 0.5], 0.).unwrap();
    let candidate = local(&map).exit(offset).unwrap();
    map.set([1, 3, 0], WATER);
    local(&map).check(offset, true).unwrap();
    assert_eq!(local(&map).access(offset, candidate), Err(Blocked::Water));
    assert!(local(&map).exit(offset).unwrap()[0] < 0.);
    map.set([1, 3, 0], GRAVEL);
    let actors = [right, [-0.55, 4., 0.5], [0.5, 4., 1.95], [0.5, 4., -0.95]];
    let near = Neighborhood {
        actors: &actors,
        ..local(&map)
    };
    near.check(p, true).unwrap();
    assert_eq!(near.exit(p), Err(Blocked::NoExit));
    let near = Neighborhood {
        actors: &actors[..3],
        ..local(&map)
    };
    let exit = near.exit(p).unwrap();
    assert!(exit[2] < 0.);
    near.access(p, exit).unwrap();
}
