use super::*;
use crate::{
    clear_line_grid,
    grid::Grid,
    overlaps_grid, step_player_with_mobility, step_player_with_vehicles,
    vehicle::{Neighborhood, BODY_HEIGHT, DRIVER_FLOOR},
    Mobility, DT, HEIGHT, RADIUS, SPEED,
};
use exa_model::{
    block::{AIR, GRAVEL, ROAD_STEP, STONE},
    player::{Body, PlayerInput, Wound},
    Equipment, EquipmentKind, WORLD_HEIGHT, WORLD_LIMIT,
};
use std::f32::consts::FRAC_PI_4;

fn road() -> Grid {
    let mut map = Grid::unknown();
    for x in [-16, 0] {
        for z in [-16, 0] {
            assert!(map.apply_chunk([x, 0, z], &[AIR; 4096]));
        }
    }
    for x in -6..=6 {
        for z in -6..=6 {
            map.set([x, 3, z], GRAVEL);
        }
    }
    map
}

fn car(x: f32, z: f32) -> VehiclePose {
    VehiclePose::new([x, 4., z], 0.).unwrap()
}

fn one(pose: VehiclePose, occupied: bool) -> VehicleObstacles {
    VehicleObstacles::new([(pose, occupied)]).unwrap()
}

fn walker(x: f32, z: f32) -> Body {
    Body {
        position: [x, 4.001, z],
        grounded: true,
        ..Body::default()
    }
}

fn forward() -> PlayerInput {
    PlayerInput {
        forward: 1.,
        ..PlayerInput::default()
    }
}

fn injured() -> Mobility {
    let mut wounds = [Wound::default(); 6];
    wounds[exa_model::player::BodyPart::LeftLeg as usize].damage = 100;
    wounds[exa_model::player::BodyPart::RightLeg as usize].damage = 100;
    Mobility::from_wounds(&wounds)
}

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.006, "{actual} vs {expected}");
}

fn walk(
    body: &mut Body,
    map: &Grid,
    actors: &[[f32; 3]],
    vehicles: &VehicleObstacles,
    ticks: usize,
) {
    for _ in 0..ticks {
        step_player_with_vehicles(
            body,
            forward(),
            false,
            map,
            actors,
            Mobility::default(),
            vehicles,
        );
        assert!(!vehicles.overlaps_actor(body.position), "{body:?}");
        assert!(!overlaps_grid(body.position, map), "{body:?}");
    }
}

fn add_cable(map: &mut Grid) {
    let kind = EquipmentKind::Cable;
    map.equipment.insert(
        1,
        Equipment {
            id: 1,
            revision: 0,
            kind,
            origin: [0, 4, 0],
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
fn empty_and_distant_snapshots_match_legacy_tick_for_tick() {
    let mut map = road();
    add_cable(&mut map);
    let actors = [[1.5, 4., 1.5]];
    let empty = VehicleObstacles::default();
    let distant = one(car(-5., -5.), true);
    let mut legacy = walker(0.5, 2.);
    let mut without = legacy;
    let mut far = legacy;
    let mut baseline = legacy;
    let shapes = equipment::collision_boxes(&map.equipment[&1]);
    for tick in 0..90 {
        let flying = (40..55).contains(&tick);
        let input = PlayerInput {
            jump: tick == 14 || (40..45).contains(&tick),
            forward: if tick < 30 { 1. } else { 0. },
            strafe: if flying { 1. } else { 0. },
            sprint: flying,
            ..PlayerInput::default()
        };
        let mobility = if tick < 10 {
            injured()
        } else {
            Mobility::default()
        };
        step_player_with_mobility(&mut legacy, input, flying, &map, &actors, mobility);
        // Compare the shared wrapper against the pre-extension geometry input
        // while the cable is inside the old 3 m equipment query.
        if tick < 30 {
            crate::step_with_geometry(
                &mut baseline,
                input,
                flying,
                |p| map.get(p),
                &actors,
                &shapes,
                mobility,
            );
            assert_eq!(baseline, legacy, "baseline tick {tick}");
        }
        for (body, vehicles) in [(&mut without, &empty), (&mut far, &distant)] {
            step_player_with_vehicles(body, input, flying, &map, &actors, mobility, vehicles);
            assert_eq!(*body, legacy, "tick {tick}");
        }
    }
}

#[test]
fn forward_and_wounded_walkers_stop_at_the_same_chassis_across_columns() {
    let map = road();
    // Centre is in the negative column, near face in the positive one.
    let pose = car(-0.25, -0.5);
    let vehicles = one(pose, false);
    for mobility in [Mobility::default(), injured()] {
        let mut body = walker(-0.25, 2.5);
        for tick in 0..45 {
            step_player_with_vehicles(&mut body, forward(), false, &map, &[], mobility, &vehicles);
            if tick == 0 {
                near(
                    2.5 - body.position[2],
                    SPEED * DT * f32::from(mobility.walk_percent()) / 100.,
                );
            }
            assert!(
                body.grounded && !vehicles.overlaps_actor(body.position),
                "{body:?}"
            );
        }
        near(body.position[2], pose.bounds().max[2] + RADIUS);
        near(body.velocity[2], 0.);
        eprintln!("walk {}% {body:?}", mobility.walk_percent());
    }
}

#[test]
fn diagonal_input_keeps_tangential_motion_on_rotated_reservation() {
    let map = road();
    let pose = VehiclePose::new([0., 4., 0.], FRAC_PI_4).unwrap();
    let vehicles = one(pose, false);
    let mut body = walker(-1.9, 0.9);
    let input = PlayerInput {
        strafe: 1.,
        ..forward()
    };
    for _ in 0..16 {
        step_player_with_vehicles(
            &mut body,
            input,
            false,
            &map,
            &[],
            Mobility::default(),
            &vehicles,
        );
        assert!(
            body.grounded && !vehicles.overlaps_actor(body.position),
            "{body:?}"
        );
    }
    near(body.position[0], pose.bounds().min[0] - RADIUS);
    near(body.position[2], 0.9 - 16. * DT * SPEED / 2f32.sqrt());
    near(body.velocity[0], 0.);
    eprintln!("slide {body:?}");
}

#[test]
fn jump_clears_the_hood_only_after_the_feet_rise_above_it() {
    let map = road();
    let vehicles = one(car(0., 0.), false);
    let mut body = walker(0., 1.55);
    for tick in 0..18 {
        let input = PlayerInput {
            jump: tick == 0,
            ..forward()
        };
        step_player_with_vehicles(
            &mut body,
            input,
            false,
            &map,
            &[],
            Mobility::default(),
            &vehicles,
        );
        assert!(
            !vehicles.overlaps_actor(body.position),
            "tick {tick} {body:?}"
        );
        if tick == 3 {
            assert!(!body.grounded && body.position[1] > 4.5 && body.position[2] > 1.38);
        }
    }
    assert!(body.grounded && body.position[2] < 1., "{body:?}");
    near(body.position[1], 4. + BODY_HEIGHT);
    eprintln!("jump {body:?}");
}

#[test]
fn accelerated_flight_distinguishes_chassis_driver_and_clear_air() {
    let map = road();
    let pose = car(0., 0.);
    let fly = |y, occupied| {
        let vehicles = one(pose, occupied);
        let mut body = Body {
            position: [0., y, 2.],
            ..Body::default()
        };
        let input = PlayerInput {
            sprint: true,
            ..forward()
        };
        for _ in 0..10 {
            step_player_with_vehicles(&mut body, input, true, &map, &[], injured(), &vehicles);
            assert!(!vehicles.overlaps_actor(body.position), "{body:?}");
        }
        near(body.position[1], y);
        eprintln!("fly y={y} occupied={occupied} {body:?}");
        body.position[2]
    };
    near(fly(4.8, false), pose.bounds().max[2] + RADIUS);
    near(fly(5.5, true), 2. * RADIUS);
    let unobstructed = 2. - 10. * SPEED * 3. * DT;
    near(fly(5.5, false), unobstructed);
    near(fly(6.1, true), unobstructed);
}

#[test]
fn high_speed_fall_lands_on_snapshot_then_loses_support_when_car_moves() {
    let map = road();
    let moved = one(car(2., 0.), false);
    for occupied in [false, true] {
        let vehicles = one(car(0., 0.), occupied);
        let top = 4.
            + if occupied {
                DRIVER_FLOOR + HEIGHT
            } else {
                BODY_HEIGHT
            };
        let mut body = Body {
            position: [0., 8., 0.],
            velocity: [0., -20., 0.],
            ..Body::default()
        };
        let fall = |body: &mut Body, obstacles| {
            step_player_with_vehicles(
                body,
                PlayerInput::default(),
                false,
                &map,
                &[],
                Mobility::default(),
                obstacles,
            );
        };
        for _ in 0..8 {
            fall(&mut body, &vehicles);
            assert!(!vehicles.overlaps_actor(body.position));
        }
        assert!(body.grounded && body.velocity[1] == 0.);
        near(body.position[1], top);
        eprintln!("land occupied={occupied} {body:?}");
        fall(&mut body, &moved);
        assert!(!body.grounded && body.position[1] < top && body.velocity[1] < 0.);
        for _ in 0..20 {
            fall(&mut body, &moved);
        }
        assert!(body.grounded);
        near(body.position[1], 4.);
        near(body.position[0], 0.);
        eprintln!("removed support {body:?}");
    }
}

#[test]
fn actor_cable_unknown_and_vehicle_each_block_in_turn() {
    let mut map = road();
    add_cable(&mut map);
    let vehicles = one(car(0.5, -1.5), true);
    let mut body = walker(0.5, 4.5);
    walk(&mut body, &map, &[[0.5, 4., 2.5]], &vehicles, 18);
    near(body.position[2], 2.5 + 2. * RADIUS);
    walk(&mut body, &map, &[], &vehicles, 22);
    near(body.position[2], 0.74 + RADIUS);
    map.equipment.remove(&1);
    let section = map.chunk([0, 0, -16]);
    map.unload_column([0, -1]);
    walk(&mut body, &map, &[], &vehicles, 12);
    near(body.position[2], RADIUS);
    assert!(map.apply_chunk([0, 0, -16], &section));
    walk(&mut body, &map, &[], &vehicles, 12);
    near(body.position[2], -1.5 + 1.1 + RADIUS);
    eprintln!("mixed {body:?}");
}

#[test]
fn real_half_steps_support_climb_but_do_not_autostep_onto_a_vehicle() {
    let mut map = road();
    for x in -2..=2 {
        map.set([x, 4, 2], ROAD_STEP + 2);
        for z in -5..=1 {
            map.set([x, 4, z], GRAVEL);
        }
    }
    let pose = VehiclePose::new([0.5, 5., -1.5], 0.).unwrap();
    Neighborhood {
        map: &map,
        actors: &[],
        vehicles: &[],
    }
    .check(pose, false)
    .unwrap();
    let vehicles = one(pose, false);
    let mut body = walker(0.5, 3.5);
    let mut half = false;
    for _ in 0..40 {
        walk(&mut body, &map, &[], &vehicles, 1);
        half |= (body.position[1] - 4.5).abs() < 0.01;
    }
    assert!(half && body.grounded, "{body:?}");
    near(body.position[1], 5.);
    near(body.position[2], pose.bounds().max[2] + RADIUS);
    eprintln!("stairs {body:?}");

    // Park across the riser. The low end is clear of the terrain but there
    // isn't room for a standing character underneath the level reservation.
    let across = VehiclePose::new([0.5, 5., 2.5], 0.).unwrap();
    Neighborhood {
        map: &map,
        actors: &[],
        vehicles: &[],
    }
    .check(across, false)
    .unwrap();
    let mut low = walker(0.5, 5.);
    walk(&mut low, &map, &[], &one(across, false), 20);
    near(low.position[1], 4.);
    near(low.position[2], across.bounds().max[2] + RADIUS);
    eprintln!("straddled tread {low:?}");
}

#[test]
fn rewind_replays_identically_after_permuting_actors_and_duplicate_columns() {
    let map = road();
    let a = (car(1.6, 0.), true);
    let b = (car(0., -2.4), false);
    let c = (car(-2.3, 0.), true);
    let original = VehicleObstacles::new([a, b, c]).unwrap();
    let shuffled = VehicleObstacles::new([c, b, a, c, a]).unwrap();
    assert_eq!(original.boxes(), shuffled.boxes());
    assert_eq!(original.boxes().len(), 5);
    let [p, q] = [[-0.9, 4., 0.], [0., 4., 2.]];
    let mut authority = walker(0., 1.);
    walk(&mut authority, &map, &[p, q], &original, 4);
    let mut replay = authority;
    for tick in 0..90 {
        let input = PlayerInput {
            strafe: if tick % 40 < 20 { 1. } else { -1. },
            forward: if tick < 45 { 1. } else { -1. },
            ..PlayerInput::default()
        };
        step_player_with_vehicles(
            &mut authority,
            input,
            false,
            &map,
            &[p, q],
            Mobility::default(),
            &original,
        );
        step_player_with_vehicles(
            &mut replay,
            input,
            false,
            &map,
            &[q, p],
            Mobility::default(),
            &shuffled,
        );
        assert_eq!(authority, replay, "tick {tick}");
        assert!(!original.overlaps_actor(replay.position), "{replay:?}");
    }
    eprintln!("replay {replay:?}");
}

#[test]
fn body_contact_is_open_at_faces_and_includes_driver_only_when_seated() {
    let pose = car(0., 0.);
    let empty = one(pose, false);
    let occupied = one(pose, true);
    let roof = pose.bounds().max[1];
    assert!(empty.overlaps_actor(pose.position()));
    assert!(empty.overlaps_actor([0., roof - 0.0005, 0.]));
    assert!(!empty.overlaps_actor([0., roof, 0.]));
    assert!(occupied.overlaps_actor([0., roof, 0.]));
    assert!(!occupied.overlaps_actor([0.65, roof, 0.]));
    assert!(!occupied.overlaps_actor([0., pose.driver_feet()[1] + HEIGHT, 0.]));
    assert!(occupied.overlaps_actor([-0.98, 4., 0.]));
    assert!(!occupied.overlaps_actor([-1., 4., 0.]));
}

#[test]
fn sight_checks_the_finite_segment_and_can_be_composed_with_grid_occlusion() {
    let mut map = road();
    let pose = car(0., 0.);
    let empty = one(pose, false);
    let occupied = one(pose, true);
    let eye = [0., 5.6, 2.];
    let target = [0., 5.6, -2.];
    assert!(clear_line_grid(eye, target, &map));
    assert!(!empty.blocks_line(eye, target));
    assert!(occupied.blocks_line(eye, target));
    assert!(occupied.blocks_line(target, eye));
    assert!(!occupied.blocks_line([0.5, 5.6, 2.], [0.5, 5.6, -2.]));
    map.set([0, 5, 1], STONE);
    assert!(!clear_line_grid(eye, target, &map));

    let a = [0., 4.5, 2.];
    let edge = [0., 4.5, pose.bounds().max[2]];
    assert!(!empty.blocks_line(a, a));
    assert!(!empty.blocks_line(a, [0., 4.5, 1.2]));
    assert!(!empty.blocks_line(a, edge));
    assert!(!empty.blocks_line(a, [0., 4.5, edge[2] - 0.00005]));
    assert!(empty.blocks_line(a, [0., 4.5, edge[2] - 0.001]));
    assert!(empty.blocks_line(edge, a));
    assert!(empty.blocks_line([0., 4.5, 0.], a));
    assert!(empty.blocks_line([0., 6., 0.], [0., 4., 0.]));
    assert!(empty.blocks_line([-4., 4.5, 4.], [4., 4.5, -4.]));
    assert!(!empty.blocks_line([0., 4.5, 0.], [0., 4.5, 0.]));
}

#[test]
fn invalid_positions_fail_closed_and_a_driver_must_fit_below_the_ceiling() {
    let pose = VehiclePose::new([1., WORLD_HEIGHT as f32 - BODY_HEIGHT, 1.], 0.).unwrap();
    let vehicles = one(pose, false);
    assert_eq!(
        VehicleObstacles::new([(car(0., 0.), false), (pose, true)]).unwrap_err(),
        Blocked::OutsideWorld
    );
    for v in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        WORLD_LIMIT as f32,
        f32::MAX,
    ] {
        let bad = [v, 4., 0.];
        assert!(VehiclePose::new(bad, 0.).is_err());
        assert!(vehicles.overlaps_actor(bad));
        assert!(vehicles.blocks_line(bad, [0., 4., 0.]));
        assert!(vehicles.blocks_line([0., 4., 0.], bad));
    }
    assert!(vehicles.overlaps_actor([0., WORLD_HEIGHT as f32 - 1., 0.]));
    // Simulate an internal violation of VehiclePose::new's invariant.
    let invalid_pose = VehiclePose {
        position: [0., 4., 0.],
        yaw: f32::NAN,
    };
    assert_eq!(
        VehicleObstacles::new([(invalid_pose, false)]).unwrap_err(),
        Blocked::InvalidPose
    );
    let mut body = walker(0., 1.5);
    let start = body;
    let invalid = PlayerInput {
        forward: f32::NAN,
        ..PlayerInput::default()
    };
    step_player_with_vehicles(
        &mut body,
        invalid,
        false,
        &road(),
        &[],
        Mobility::default(),
        &one(car(0., 0.), true),
    );
    assert_eq!(body, start);
}

fn rising() -> Body {
    Body {
        position: [0., 4.1, 0.],
        velocity: [0., 100., 0.],
        ..Body::default()
    }
}

fn overhead() -> VehiclePose {
    VehiclePose::new([0., 9., 0.], 0.).unwrap()
}

#[test]
fn restored_rise_sweeps_the_last_fraction_then_falls() {
    let map = road();
    let pose = overhead();
    // Geometry-only snapshot: isolate the second broad phase. A real fleet
    // must reject this unsupported pose, even with no other actors.
    assert_eq!(
        Neighborhood {
            map: &map,
            actors: &[],
            vehicles: &[]
        }
        .check(pose, false),
        Err(Blocked::Unsupported)
    );
    let vehicles = one(pose, false);
    let bottom = pose.bounds().min[1];
    let mut body = rising();
    assert!(body.position[1] + HEIGHT + 3. < bottom);
    let step = |b: &mut Body, shapes: &VehicleObstacles| {
        step_player_with_vehicles(
            b,
            PlayerInput::default(),
            false,
            &map,
            &[],
            Mobility::default(),
            shapes,
        );
    };
    let mut open = body;
    step(&mut open, &VehicleObstacles::default());
    near(open.position[1], body.position[1] + (100. - 23. * DT) * DT);
    assert!(open.velocity[1] > 99. && vehicles.overlaps_actor(open.position));
    step(&mut body, &vehicles);
    eprintln!("restored rise: open={open:?}, overhead={body:?}");
    assert!(body.position[1] > rising().position[1] + 3.);
    near(body.position[1] + HEIGHT, bottom);
    assert!(!vehicles.overlaps_actor(body.position));
    near(body.velocity[1], 0.);
    let contact = body.position[1];
    step(&mut body, &vehicles);
    eprintln!("after overhead contact: {body:?}");
    assert!(body.position[1] < contact && body.velocity[1] < 0.);
}

#[test]
fn supported_vehicle_keeps_the_real_ceiling_in_the_sweep() {
    let mut map = road();
    let pose = overhead();
    for x in -1..=0 {
        for z in -2..=1 {
            map.set([x, 8, z], STONE);
        }
    }
    let mut body = rising();
    Neighborhood {
        map: &map,
        actors: &[body.position],
        vehicles: &[],
    }
    .check(pose, false)
    .unwrap();
    let mut control = body;
    step_player_with_mobility(
        &mut control,
        PlayerInput::default(),
        false,
        &map,
        &[],
        Mobility::default(),
    );
    step_player_with_vehicles(
        &mut body,
        PlayerInput::default(),
        false,
        &map,
        &[],
        Mobility::default(),
        &one(pose, false),
    );
    eprintln!("supported rise: terrain={control:?}, with vehicle={body:?}");
    for result in [control, body] {
        near(result.position[1] + HEIGHT, 8.);
        near(result.velocity[1], 0.);
        assert!(!overlaps_grid(result.position, &map));
    }
}

#[test]
fn rise_query_is_bounded_and_only_extends_the_upper_face() {
    let mut body = rising();
    let default_area = equipment_bounds(&body);
    let sweep = sweep_bounds(&body);
    assert!(!default_area.overlaps(&overhead().bounds()));
    assert!(sweep.overlaps(&overhead().bounds()));
    assert_eq!(sweep.min, default_area.min);
    for i in [0, 2] {
        assert_eq!(sweep.max[i], default_area.max[i]);
    }
    near(sweep.max[1], body.position[1] + HEIGHT + 100. * DT);
    for speed in [
        -100.,
        0.,
        8.2,
        12.6,
        101.,
        f32::MAX,
        f32::INFINITY,
        f32::NAN,
    ] {
        body.velocity[1] = speed;
        assert_eq!(sweep_bounds(&body), default_area);
    }
}

#[test]
fn protected_faces_use_full_height_without_vetoing_world_exit() {
    let vehicles = one(car(0., 0.), false);
    let residents = [[2., 4., 0.]];
    let frontier = FrontierObstacles {
        vehicles: &vehicles,
        residents: &residents,
    };
    for (x, top) in [(0., 4. + BODY_HEIGHT), (2., 4. + HEIGHT)] {
        assert!(!frontier.intersects([x, top, 0.]));
        assert!(frontier.intersects([x, top - 0.0001, 0.]));
        assert!(!frontier.intersects([x, 4. - HEIGHT, 0.]));
        assert!(frontier.intersects([x, 4. - HEIGHT + 0.0001, 0.]));
    }
    assert!(!frontier.intersects([0., -2.1, 0.]));
    assert!(vehicles.overlaps_actor([0., -2.1, 0.]));
}

#[test]
fn ordinary_actor_contact_matches_unprotected_geometry() {
    let map = road();
    let empty = VehicleObstacles::default();
    let actors = [[0., 4., 0.]];
    let mut body = walker(0., 1.5);
    let mut baseline = body;
    for _ in 0..18 {
        crate::step_with_geometry(
            &mut baseline,
            forward(),
            false,
            |p| map.get(p),
            &actors,
            &[],
            Mobility::default(),
        );
        crate::step_player_with_frontier(
            &mut body,
            forward(),
            false,
            &map,
            &actors,
            Mobility::default(),
            FrontierObstacles {
                vehicles: &empty,
                residents: &[],
            },
        );
        assert_eq!(body, baseline);
    }
    near(body.position[2], 2. * RADIUS);
}

#[test]
fn frontier_replay_matches_each_body_for_rise_and_resident_contact() {
    let map = road();
    let seat = (car(-2., 0.), true);
    let high = (overhead(), false);
    let authority_shapes = VehicleObstacles::new([seat, high]).unwrap();
    let replay_shapes = VehicleObstacles::new([high, seat, seat]).unwrap();
    let p = [0., 4., 0.];
    let q = [2., 4., 0.];
    for fast in [true, false] {
        let mut authority = if fast { rising() } else { walker(0., 2.) };
        let mut replay = authority;
        // The overhead snapshot is geometry only. Leave the rising lane empty.
        let residents = [p, q];
        let reversed = [q, p];
        let count = if fast { 0 } else { residents.len() };
        for tick in 0..24 {
            let input = if fast {
                PlayerInput::default()
            } else {
                forward()
            };
            for (body, vehicles, residents) in [
                (&mut authority, &authority_shapes, &residents[..count]),
                (&mut replay, &replay_shapes, &reversed[..count]),
            ] {
                let frontier = FrontierObstacles {
                    vehicles,
                    residents,
                };
                crate::step_player_with_frontier(
                    body,
                    input,
                    false,
                    &map,
                    &[[2., 4., 2.]],
                    Mobility::default(),
                    frontier,
                );
                assert!(!frontier.intersects(body.position));
            }
            assert_eq!(authority, replay, "fast={fast}, tick={tick}");
            if fast && tick == 0 {
                near(authority.position[1] + HEIGHT, 9.);
                near(authority.velocity[1], 0.);
            }
        }
        if fast {
            assert!(authority.position[1] < 7.);
        } else {
            near(authority.position[2], 2. * RADIUS);
        }
    }
}
