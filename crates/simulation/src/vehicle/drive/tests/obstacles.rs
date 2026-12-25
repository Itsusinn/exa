use super::*;
use exa_model::{
    block::{PLANK, ROAD_LANDING, ROAD_STEP, STONE, WATER},
    Equipment, EquipmentKind, WORLD_LIMIT,
};
use std::f32::consts::{FRAC_PI_4, PI};

fn rejected(
    near: &Neighborhood<'_>,
    state: DriveState,
    input: PlayerInput,
    reason: Blocked,
) -> DriveStep {
    let out = step(near, state, car(105_000), input).unwrap();
    assert_eq!(out.stop, Some(Stop::Blocked(reason)));
    assert_eq!(out.state, DriveState::parked(state.pose));
    assert_eq!(out.spent_millijoules, 0);
    assert_eq!(out.boost, Boost::Idle);
    assert_eq!(out.assembly.fuel_millijoules(), 105_000);
    out
}

#[test]
fn wall_in_second_segment_rolls_back_the_whole_tick_then_allows_backing_out() {
    let mut map = road();
    map.set([0, 4, -1], STONE);
    let near = local(&map);
    let state = at(1.35, BOOST_MM_S);
    near.try_step(state.pose, [0.5, 1.175], 0., true).unwrap();
    let mut out = rejected(&near, state, powered(), Blocked::Riser);
    assert_eq!(
        out.impact,
        Some(Impact {
            slot: FrontAxle,
            closing_mm_s: 10500,
            damage: 85
        })
    );
    assert_eq!(out.assembly.durability(FrontAxle), Some(15));
    let damaged = out.assembly;
    for _ in 0..120 {
        out = step(&near, out.state, out.assembly, powered()).unwrap();
        assert_eq!(out.assembly, damaged);
        assert_eq!(out.impact, None);
        assert_eq!(out.spent_millijoules, 0);
        assert!(out.state.pose.bounds().min[2] >= 0.);
    }
    assert_eq!(out.stop, Some(Stop::Blocked(Blocked::Riser)));
    let stopped = out.state;
    for _ in 0..20 {
        advance(
            &near,
            &mut out.state,
            &mut out.assembly,
            keys(-1., 0., true),
        );
    }
    assert!(out.state.pose.position()[2] > stopped.pose.position()[2] + 1.);
    assert_eq!(out.state.speed_mm_s(), -3000);
}

#[test]
fn front_axle_failure_persists_until_repaired_and_reverse_hits_rear_axle() {
    let mut map = road();
    map.set([0, 4, -1], STONE);
    let near = local(&map);
    let mut worn = car(105_000);
    worn.impact(FrontAxle, 11000).unwrap();
    let hit = step(&near, at(1.2, 6000), worn, powered()).unwrap();
    assert_eq!(hit.impact.unwrap().damage, 10);
    assert_eq!(hit.assembly.durability(FrontAxle), Some(0));
    let reverse = keys(-1., 0., true);
    let stuck = step(&near, hit.state, hit.assembly, reverse).unwrap();
    assert_eq!(
        stuck.stop,
        Some(Stop::Disabled(VehicleError::Broken(FrontAxle)))
    );
    let mut parts = stuck.assembly;
    assert_eq!(parts.repair(EMPTY, FrontAxle, "exa:craft/scrap"), Ok(50));
    let restored = step(&near, stuck.state, parts, reverse).unwrap();
    assert_eq!(restored.state.speed_mm_s(), -150);

    map.set([0, 4, -1], AIR);
    map.set([0, 4, 2], STONE);
    let near = local(&map);
    let back = rejected(&near, at(0.85, -3000), reverse, Blocked::Riser);
    assert_eq!(
        back.impact,
        Some(Impact {
            slot: RearAxle,
            closing_mm_s: 3000,
            damage: 10
        })
    );
    assert_eq!(back.assembly.durability(FrontAxle), Some(100));
    let tap = rejected(&near, at(0.85, -2000), reverse, Blocked::Riser);
    assert_eq!(tap.assembly, car(105_000));
}

#[test]
fn fast_glancing_contact_uses_small_normal_component() {
    let mut map = road();
    for z in -4..=4 {
        map.set([1, 4, z], STONE);
    }
    let pose = VehiclePose::new([0.18, 4., 0.5], 0.1).unwrap();
    let state = DriveState::new(pose, BOOST_MM_S).unwrap();
    let tap = rejected(&local(&map), state, powered(), Blocked::Riser);
    assert_eq!(tap.impact, None);
    assert_eq!(tap.assembly, car(105_000));
}

#[test]
fn invalid_start_including_rider_clearance_never_settles_or_charges() {
    let mut map = road();
    let state = at(1.35, BOOST_MM_S);
    let floating =
        DriveState::new(VehiclePose::new([0.5, 4.5, 1.35], 0.).unwrap(), BOOST_MM_S).unwrap();
    let check = |map: &Grid, state: DriveState, reason| {
        let out = step(&local(map), state, car(105_000), powered()).unwrap();
        assert_eq!(out.state, DriveState::parked(state.pose));
        assert_eq!(out.stop, Some(Stop::InvalidStart(reason)));
        assert_eq!(out.assembly, car(105_000));
        assert_eq!(out.impact, None);
    };
    check(&map, floating, Blocked::Unsupported);
    map.set([0, 6, 1], STONE);
    local(&map).check(state.pose, false).unwrap();
    check(&map, state, Blocked::Terrain);
    map.unload_column([0, 0]);
    check(&map, state, Blocked::Unknown);
}

#[test]
fn water_gap_and_unknown_column_stop_safely_and_loading_resumes_from_rest() {
    for (block, reason) in [(WATER, Blocked::Water), (AIR, Blocked::Unsupported)] {
        let mut map = road();
        map.set([0, 3, -1], block);
        assert_eq!(
            rejected(&local(&map), at(1.35, BOOST_MM_S), powered(), reason).impact,
            None
        );
    }
    let mut map = road();
    map.unload_column([0, -1]);
    let mut out = rejected(
        &local(&map),
        at(1.1, BOOST_MM_S),
        powered(),
        Blocked::Unknown,
    );
    for _ in 0..90 {
        let retry = step(&local(&map), out.state, out.assembly, powered()).unwrap();
        assert_eq!(retry, out);
        out = retry;
    }
    road_chunk(&mut map, 0, -16);
    let resumed = step(&local(&map), out.state, out.assembly, powered()).unwrap();
    assert_eq!(resumed.state.speed_mm_s(), 150);
    assert_eq!(resumed.spent_millijoules, 0);
}

#[test]
fn human_and_zombie_feet_turn_clearance_and_vehicle_occupancy() {
    let map = road();
    let state = at(1.35, BOOST_MM_S);
    for feet in [[0.5, 4., -0.3], [1.4, 4., -0.3]] {
        let near = Neighborhood {
            actors: &[feet],
            ..local(&map)
        };
        let stop = rejected(&near, state, powered(), Blocked::Actor);
        assert_eq!(stop.assembly, car(105_000));
    }
    let turn = Neighborhood {
        actors: &[[1.505, 4., 1.35]],
        ..local(&map)
    };
    assert_eq!(
        step(&turn, state, car(105_000), powered()).unwrap().stop,
        None
    );
    let stop = rejected(&turn, state, keys(1., 1., true), Blocked::Actor);
    assert_eq!(stop.impact, None);
    let boxes = at(-1.15, 0).pose.occupancy(true).collect::<Vec<_>>();
    let convoy = Neighborhood {
        vehicles: &boxes,
        ..local(&map)
    };
    let stop = rejected(&convoy, state, powered(), Blocked::Vehicle);
    assert_eq!(stop.impact.unwrap().slot, FrontAxle);
}

#[test]
fn cable_uses_actual_device_shape_inside_the_second_segment() {
    let mut map = road();
    let kind = EquipmentKind::Cable;
    map.equipment.insert(
        1,
        Equipment {
            id: 1,
            revision: 0,
            kind,
            origin: [0, 4, -1],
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
    let state = at(1.1, BOOST_MM_S);
    let near = local(&map);
    near.try_step(state.pose, [0.5, 0.925], 0., true).unwrap();
    let stop = rejected(&near, state, powered(), Blocked::Equipment);
    assert_eq!(stop.impact.unwrap().damage, 85);
}

#[test]
fn distant_diagonals_keep_sweep_limits_and_both_world_edges_stop_without_damage() {
    for (origin, dir, yaw) in [(-WORLD_LIMIT, -1., 0.), (WORLD_LIMIT - 16, 1., PI)] {
        let mut map = Grid::unknown();
        road_chunk(&mut map, origin, origin);
        let near = local(&map);
        let middle = (origin + 8) as f32;
        let pose = VehiclePose::new([middle, 4., middle], FRAC_PI_4).unwrap();
        let mut state = DriveState::new(pose, BOOST_MM_S).unwrap();
        let mut assembly = car(2_000_000);
        for _ in 0..15 {
            let old = state.pose.position();
            advance(&near, &mut state, &mut assembly, keys(1., 1., true));
            let new = state.pose.position();
            assert!(((new[0] - old[0]).hypot(new[2] - old[2]) - 0.35).abs() < 0.003);
        }
        let edge = dir * (WORLD_LIMIT as f32 - 1.35);
        let pose = VehiclePose::new([middle, 4., edge], yaw).unwrap();
        let state = DriveState::new(pose, BOOST_MM_S).unwrap();
        let out = rejected(&near, state, powered(), Blocked::OutsideWorld);
        assert_eq!(out.impact, None);
        let tiny = step(
            &near,
            DriveState::parked(pose),
            car(1),
            keys(0.0001, 1., true),
        )
        .unwrap();
        assert_eq!(tiny.state, DriveState::parked(pose));
    }
}

#[test]
fn drive_and_reverse_over_half_treads_and_dry_bridge_above_water() {
    for (tread, deck) in [(ROAD_STEP + 2, GRAVEL), (ROAD_LANDING, PLANK)] {
        let mut map = road();
        for x in -1..=1 {
            map.set([x, 4, -1], tread);
            for z in -10..=-2 {
                map.set([x, 3, z], WATER);
                map.set([x, 4, z], deck);
            }
        }
        let near = local(&map);
        let mut state = at(3.25, BOOST_MM_S);
        let mut assembly = car(10_000_000);
        let mut levels = vec![4.];
        let mut on_tread = None;
        for input in
            std::iter::repeat_n(powered(), 14).chain(std::iter::repeat_n(keys(-1., 0., false), 130))
        {
            advance(&near, &mut state, &mut assembly, input);
            let y = state.pose.position()[1];
            if y == 4.5 && state.speed_mm_s() > 0 {
                on_tread = Some(state.pose);
            }
            if levels.last() != Some(&y) {
                levels.push(y);
            }
        }
        assert_eq!(levels, [4., 4.5, 5., 4.5, 4.]);
        assert_eq!(assembly.fuel_millijoules(), 10_000_000 - 14 * 105_000);

        let pose = on_tread.expect("crossed the ascending half-step");
        let brake = PlayerInput {
            jump: true,
            ..powered()
        };
        let stopped = step(&near, DriveState::new(pose, 350).unwrap(), assembly, brake).unwrap();
        assert_eq!(stopped.stop, None);
        assert_eq!(stopped.state, DriveState::parked(pose));
        assert_eq!(stopped.assembly, assembly);
        assert_eq!(
            step(&near, stopped.state, assembly, PlayerInput::default()).unwrap(),
            stopped
        );
    }
}
