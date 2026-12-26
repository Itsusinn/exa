use super::*;
use crate::grid::Grid;
use exa_model::{
    block::{AIR, GRAVEL},
    vehicle::{AssemblyFields, ServiceContext, VehicleSlot::*, FUEL_CAPACITY_MILLIJOULES},
};

mod obstacles;

const EMPTY: ServiceContext = ServiceContext {
    moving: false,
    occupied: false,
    cargo_nonempty: false,
};

fn car(fuel_millijoules: u64) -> VehicleAssembly {
    VehicleAssembly::from_fields(AssemblyFields {
        front_axle: Some(100),
        rear_axle: Some(100),
        seat: Some(100),
        engine: Some(100),
        cargo_box: Some(100),
        fuel_millijoules,
    })
    .unwrap()
}

fn road_chunk(map: &mut Grid, x: i32, z: i32) {
    let mut blocks = [AIR; 4096];
    blocks[3 * 256..4 * 256].fill(GRAVEL);
    assert!(map.apply_chunk([x, 0, z], &blocks));
}

fn road() -> Grid {
    let mut map = Grid::unknown();
    for x in [-16, 0] {
        for z in (-96..32).step_by(16) {
            road_chunk(&mut map, x, z);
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

fn at(z: f32, speed: i32) -> DriveState {
    DriveState::new(VehiclePose::new([0.5, 4., z], 0.).unwrap(), speed).unwrap()
}

#[test]
fn driver_velocity_uses_signed_speed_and_keeps_the_float_operation_order() {
    let yaw = -0.71_f32;
    let pose = VehiclePose::new([-16., 4., 0.5], yaw).unwrap();
    for speed in [-REVERSE_MM_S, -1, 0, 1, 9_673, BOOST_MM_S] {
        let driver = DriveState::new(pose, speed).unwrap().driver_body();
        assert_eq!(
            driver.position,
            [-16., 4. + crate::vehicle::DRIVER_FLOOR, 0.5]
        );
        assert!(!driver.grounded);
        let expected = [yaw.sin(), 0., -yaw.cos()].map(|v| v * speed as f32 / 1000.);
        assert_eq!(
            driver.velocity.map(f32::to_bits),
            expected.map(f32::to_bits)
        );
    }
}

#[test]
fn last_drive_keeps_the_powered_destination_but_reserves_a_stationary_exit() {
    let map = road();
    let start = at(-8., PEDAL_MM_S);
    let trial = step(
        &local(&map),
        start,
        car(FUEL_CAPACITY_MILLIJOULES),
        powered(),
    )
    .unwrap();
    assert!(trial.spent_millijoules > 0 && trial.state.speed_mm_s() > PEDAL_MM_S);
    assert_ne!(trial.state.pose, start.pose);
    let last = i64::MAX as u64 - 1;
    assert_eq!(trial.state_for_revision(last - 1), trial.state);
    let parked = trial.state_for_revision(last);
    assert_eq!(parked, DriveState::parked(trial.state.pose));
    assert_eq!(parked.driver_body().velocity, [0.; 3]);
}

fn keys(forward: f32, strafe: f32, sprint: bool) -> PlayerInput {
    PlayerInput {
        forward,
        strafe,
        sprint,
        ..Default::default()
    }
}

fn powered() -> PlayerInput {
    keys(1., 0., true)
}

fn advance(
    near: &Neighborhood<'_>,
    state: &mut DriveState,
    assembly: &mut VehicleAssembly,
    input: PlayerInput,
) -> DriveStep {
    let result = step(near, *state, *assembly, input).unwrap();
    assert_eq!(result.stop, None, "{state:?}");
    assert_eq!(
        assembly.fuel_millijoules() - result.assembly.fuel_millijoules(),
        result.spent_millijoules
    );
    near.check(result.state.pose, true).unwrap();
    *state = result.state;
    *assembly = result.assembly;
    result
}

#[test]
fn signed_speed_input_and_neighbor_validation_precede_integration() {
    let map = road();
    let near = local(&map);
    let state = at(2., 1000);
    for invalid in [i32::MIN, -3001, 10501, i32::MAX] {
        assert_eq!(
            DriveState::new(state.pose, invalid),
            Err(DriveError::InvalidSpeed)
        );
    }
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.01, 1.01] {
        for input in [
            keys(bad, 1., true),
            keys(1., bad, true),
            PlayerInput {
                yaw: bad * TAU,
                ..powered()
            },
            PlayerInput {
                pitch: bad * 1.5,
                ..powered()
            },
        ] {
            assert_eq!(
                step(&near, state, car(1), input),
                Err(DriveError::InvalidInput)
            );
        }
    }
    let mut invalid = state.pose.bounds();
    invalid.max[2] = f32::NAN;
    let mut outside = state.pose.bounds();
    outside.min[1] = -0.5;
    for bad in [
        Neighborhood {
            actors: &[[1., f32::NAN, 1.]],
            ..local(&map)
        },
        Neighborhood {
            vehicles: &[invalid],
            ..local(&map)
        },
        Neighborhood {
            vehicles: &[outside],
            ..local(&map)
        },
    ] {
        assert_eq!(
            step(&bad, state, car(1), powered()),
            Err(DriveError::InvalidNeighbor)
        );
    }
}

#[test]
fn partial_throttle_only_charges_when_assist_beats_the_ordinary_tick() {
    let map = road();
    let near = local(&map);
    for speed in [0, 3400, 5850, 5900, 6000, 6150, 8000, 10500] {
        for axis in [-0.5, 0., 0.25, 0.5, 0.6, 0.75, 1.] {
            let run = |sprint, fuel| {
                step(&near, at(0., speed), car(fuel), keys(axis, 0., sprint)).unwrap()
            };
            let pedal = run(false, 105_000);
            let assisted = run(true, 105_000);
            let empty = run(true, 0);
            assert_eq!(empty.state, pedal.state);
            assert_eq!(empty.spent_millijoules, 0);
            if assisted.state.speed_mm_s() > pedal.state.speed_mm_s() {
                assert!(assisted.state.speed_mm_s() > PEDAL_MM_S);
                assert!(assisted.state.speed_mm_s() >= speed);
                assert_eq!(
                    assisted.spent_millijoules,
                    assisted.state.speed_mm_s() as u64 * 10
                );
            } else {
                assert_eq!(assisted, pedal);
            }
        }
    }
}

#[test]
fn forty_pedal_ticks_then_thirty_power_ticks_and_thirty_at_cruise() {
    let map = road();
    let near = local(&map);
    let mut state = at(0., 0);
    let mut assembly = car(FUEL_CAPACITY_MILLIJOULES);
    let mut spent = 0;
    for tick in 1..=100 {
        let out = advance(&near, &mut state, &mut assembly, powered());
        assert_eq!(state.speed_mm_s(), (tick * 150).min(10500));
        if tick <= 40 {
            assert_eq!(out.boost, Boost::Idle);
            assert_eq!(out.spent_millijoules, 0);
        } else {
            assert_eq!(out.boost, Boost::Active);
            assert_eq!(out.spent_millijoules, state.speed_mm_s() as u64 * 10);
        }
        spent += out.spent_millijoules;
    }
    assert_eq!(spent, 5_647_500);
    assert!((state.pose.position()[2] + 22.925).abs() < 0.001);
    for _ in 0..60 {
        let out = advance(&near, &mut state, &mut assembly, keys(1., 0., false));
        assert_eq!(out.spent_millijoules, 0);
    }
    assert_eq!(state.speed_mm_s(), 6000);
    assert!(state.speed_mm_s() as f32 / 1000. > crate::SPEED);
}

#[test]
fn one_plank_pays_for_571_cruise_ticks_across_negative_columns() {
    let mut map = Grid::unknown();
    for z in (-224..16).step_by(16) {
        road_chunk(&mut map, 0, z);
    }
    let near = local(&map);
    let mut state = at(0., BOOST_MM_S);
    state.pose = VehiclePose::new([8., 4., 0.], 0.).unwrap();
    let mut assembly = car(0);
    assert_eq!(assembly.load_one(EMPTY, "exa:plank"), Ok(60_000_000));
    for _ in 0..571 {
        let out = advance(&near, &mut state, &mut assembly, powered());
        assert_eq!(out.spent_millijoules, 105_000);
    }
    assert!((state.pose.position()[2] + 199.85).abs() < 0.005);
    assert_eq!(assembly.fuel_millijoules(), 45_000);
    for _ in 0..61 {
        let out = advance(&near, &mut state, &mut assembly, powered());
        assert!(matches!(out.boost, Boost::Short { .. }));
        assert_eq!(out.spent_millijoules, 0);
    }
    assert_eq!(state.speed_mm_s(), PEDAL_MM_S);
}

#[test]
fn exact_exhaustion_short_residue_and_empty_are_different() {
    let map = road();
    let near = local(&map);
    let state = at(0., PEDAL_MM_S);
    for fuel in [0, 1, 61_499, 61_500, 61_501, FUEL_CAPACITY_MILLIJOULES] {
        let out = step(&near, state, car(fuel), powered()).unwrap();
        let (speed, cost, boost) = match fuel {
            0 => (6000, 0, Boost::Unavailable(VehicleError::InsufficientFuel)),
            1..=61499 => (
                6000,
                0,
                Boost::Short {
                    required_millijoules: 61_500,
                },
            ),
            61500 => (6150, 61500, Boost::Exhausted),
            _ => (6150, 61500, Boost::Active),
        };
        assert_eq!(
            (out.state.speed_mm_s(), out.spent_millijoules, out.boost),
            (speed, cost, boost)
        );
        assert_eq!(out.assembly.fuel_millijoules(), fuel - cost);
    }
}

#[test]
fn braking_coasting_and_reversing_pass_through_rest_without_power() {
    let map = road();
    let near = local(&map);
    for (input, ticks) in [
        (
            PlayerInput {
                jump: true,
                ..powered()
            },
            30,
        ),
        (keys(0., 0., true), 140),
        (keys(-1., 0., true), 30),
    ] {
        let mut state = at(0., BOOST_MM_S);
        let mut assembly = car(100_000_000);
        for tick in 1..=ticks {
            let out = advance(&near, &mut state, &mut assembly, input);
            assert_eq!(out.spent_millijoules, 0);
            assert_eq!(state.speed_mm_s() == 0, tick == ticks);
        }
        let stopped = state;
        for _ in 0..30 {
            advance(&near, &mut state, &mut assembly, input);
        }
        if input.forward < 0. {
            assert_eq!(state.speed_mm_s(), -3000);
            assert!(state.pose.position()[2] > stopped.pose.position()[2]);
        } else {
            assert_eq!(state, stopped);
        }
        assert_eq!(assembly, car(100_000_000));
    }
}

#[test]
fn steering_follows_signed_travel_and_wraps_independently_of_look_and_actions() {
    let map = road();
    let near = local(&map);
    for steer in [-1., 1.] {
        for throttle in [-1., 0., 1.] {
            let input = keys(throttle, steer, true);
            let drive = |i| step(&near, at(1., 0), car(0), i).unwrap();
            let out = drive(input);
            assert_eq!(
                out,
                drive(PlayerInput {
                    yaw: -TAU,
                    pitch: 1.5,
                    descend: true,
                    pickup: true,
                    attack: true,
                    ..input
                })
            );
            let yaw = out.state.pose.yaw();
            assert!((yaw - steer * throttle * 0.005 / 2.2).abs() < 1e-6);
            assert_eq!(out.state.pose == at(1., 0).pose, throttle == 0.);
        }
        let start = VehiclePose::new([0.5, 4., 1.], TAU * steer).unwrap();
        let state = DriveState::new(start, BOOST_MM_S).unwrap();
        let out = step(&near, state, car(105_000), keys(1., steer, true)).unwrap();
        assert_eq!(out.stop, None);
        assert!((out.state.pose.yaw() - steer * 0.045).abs() < 1e-6);
    }
}

#[test]
fn broken_or_missing_drivetrain_stops_but_engine_failure_only_limits_power() {
    let map = road();
    let near = local(&map);
    let state = at(0., PEDAL_MM_S);
    for slot in [FrontAxle, RearAxle, Seat, Engine, CargoBox] {
        for broken in [false, true] {
            let mut assembly = car(if slot == Engine && !broken {
                0
            } else {
                200_000
            });
            let reason = if broken {
                assembly.impact(slot, 12000).unwrap();
                VehicleError::Broken(slot)
            } else {
                assembly.remove(EMPTY, slot).unwrap();
                VehicleError::Missing(slot)
            };
            let out = step(&near, state, assembly, powered()).unwrap();
            match slot {
                Engine => {
                    assert_eq!(out.boost, Boost::Unavailable(reason));
                    assert_eq!(out.state.speed_mm_s(), PEDAL_MM_S);
                    assert_eq!(out.assembly, assembly);
                }
                CargoBox => assert_eq!(out.boost, Boost::Active),
                _ => {
                    assert_eq!(out.stop, Some(Stop::Disabled(reason)));
                    assert_eq!(out.state, DriveState::parked(state.pose));
                    assert_eq!(out.assembly, assembly);
                }
            }
            if broken {
                assembly.repair(EMPTY, slot, slot.repair_item()).unwrap();
                let out = step(&near, state, assembly, powered()).unwrap();
                assert_eq!(out.boost, Boost::Active);
            }
        }
    }
}

#[test]
fn rapid_control_changes_replay_exactly_from_snapshot() {
    let map = road();
    let near = local(&map);
    let mut state = at(12., 5700);
    let mut assembly = car(9_500_000);
    let inputs = (0..240)
        .map(|i| PlayerInput {
            jump: i % 29 == 28,
            yaw: (i % 6) as f32,
            ..keys(
                if i % 17 == 16 { -1. } else { 1. },
                if i % 2 == 0 { 1. } else { -1. },
                i % 5 != 4,
            )
        })
        .collect::<Vec<_>>();
    let path = inputs
        .iter()
        .map(|&input| advance(&near, &mut state, &mut assembly, input))
        .collect::<Vec<_>>();
    let base = path[42];
    assert!(base.assembly.fuel_millijoules() < 9_500_000);
    let pose = VehiclePose::new(base.state.pose.position(), base.state.pose.yaw()).unwrap();
    let mut replay = DriveState::new(pose, base.state.speed_mm_s()).unwrap();
    let mut parts = VehicleAssembly::from_fields(base.assembly.fields()).unwrap();
    for (&input, expected) in inputs[43..].iter().zip(&path[43..]) {
        assert_eq!(&advance(&near, &mut replay, &mut parts, input), expected);
    }
}
