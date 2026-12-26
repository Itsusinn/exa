//! Typed fixtures at the prepared-scene boundary. Nothing here sends,
//! acknowledges or modifies a real input queue.
use super::*;
use exa_protocol::{
    community::Resident,
    frontier::PublicScene,
    vehicle::{Driver, VehicleTarget},
    Actor3d, GameMode, AIR, GRAVEL, STONE,
};
use exa_simulation::vehicle::VehiclePose;

mod neighbors;
mod replay;

const MAX_REVISION: u64 = i64::MAX as u64;

fn fill(map: &mut Grid, z: i32) {
    let mut blocks = [AIR; 4096];
    blocks[3 * 256..4 * 256].fill(GRAVEL);
    assert!(map.apply_chunk([0, 0, z], &blocks));
}

fn road() -> Grid {
    let mut map = Grid::unknown();
    fill(&mut map, 0);
    map
}

fn gas() -> PlayerInput {
    PlayerInput {
        forward: 1.,
        sprint: true,
        yaw: -1.8,
        pitch: 0.25,
        ..Default::default()
    }
}

fn car(speed: i32) -> VehicleSnapshot {
    VehicleSnapshot {
        target: VehicleTarget {
            id: 11,
            revision: 7,
        },
        anchor: [8., 4., 9.],
        yaw: 0.,
        speed_mm_s: speed,
        durability: [Some(100); 5],
        fuel_millijoules: 2_000_000,
        driver: Some(Driver {
            player_id: 1,
            yaw: 0.7,
            pitch: -0.5,
        }),
    }
}

fn body(row: VehicleSnapshot) -> Body {
    let pose = VehiclePose::new(row.anchor, row.yaw).unwrap();
    Body {
        position: pose.driver_feet(),
        velocity: pose.forward().map(|v| v * row.speed_mm_s as f32 / 1000.),
        grounded: false,
    }
}

fn player(id: u32, position: Feet) -> Actor3d {
    Actor3d {
        id,
        position,
        yaw: 0.,
        kind: 0,
        hp: 100,
        max_hp: 100,
    }
}

fn frame(
    local: VehicleSnapshot,
    others: &[VehicleSnapshot],
    mut actors: Vec<Actor3d>,
    residents: Vec<Resident>,
) -> PreparedScene {
    let mut cars = vec![local];
    cars.extend_from_slice(others);
    for &v in &cars {
        if let Some(d) = v.driver {
            actors.push(Actor3d {
                yaw: d.yaw,
                ..player(d.player_id, body(v).position)
            });
        }
    }
    actors.sort_by_key(|a| a.id);
    let rows = PublicScene::new(cars, residents).unwrap();
    PreparedScene::new(GameMode::Survival, 1, body(local).position, &actors, rows).unwrap()
}

fn solo(local: VehicleSnapshot) -> Prediction {
    Prediction::new(&frame(local, &[], vec![], vec![]), 1, body(local)).unwrap()
}

#[test]
fn pedal_steer_coast_brake_and_reverse_match_each_shared_step() {
    let map = road();
    let near = Neighborhood {
        map: &map,
        actors: &[],
        vehicles: &[],
    };
    let mut local = car(0);
    local.durability[3] = None;
    local.fuel_millijoules = 0;
    let mut prediction = solo(local);
    let mut state = DriveState::parked(VehiclePose::new(local.anchor, local.yaw).unwrap());
    let mut assembly = local.validated_assembly().unwrap();
    let pedal = PlayerInput {
        sprint: false,
        ..gas()
    };
    let steer = PlayerInput {
        strafe: 1.,
        ..pedal
    };
    let coast = PlayerInput {
        forward: 0.,
        ..pedal
    };
    let brake = PlayerInput {
        jump: true,
        ..pedal
    };
    let back = PlayerInput {
        forward: -1.,
        yaw: 2.,
        ..steer
    };
    let mut turned = 0.;
    for (i, (input, speed)) in [
        (pedal, 150),
        (steer, 300),
        (coast, 225),
        (brake, 0),
        (back, -150),
    ]
    .into_iter()
    .enumerate()
    {
        let direct = drive::step(&near, state, assembly, input).unwrap();
        assert_eq!(prediction.step(&map, input), Ok(direct.stop));
        let sample = prediction.sample();
        state = direct.state;
        assembly = direct.assembly;
        assert_eq!(sample.state, state);
        assert_eq!(sample.row.validated_assembly(), Some(assembly));
        assert_eq!(sample.state.speed_mm_s(), speed);
        assert_eq!(sample.predicted_revision(), 8 + i as u64);
        assert_eq!(sample.view(), [input.yaw, input.pitch]);
        assert_eq!(sample.body.position, state.pose.driver_feet());
        assert_eq!(
            sample.body.velocity,
            state.pose.forward().map(|v| v * speed as f32 / 1000.)
        );
        assert!(!sample.body.grounded);
        assert_eq!(sample.fuel_millijoules(), 0);
        if i == 0 {
            assert_eq!(state.pose.yaw(), 0.);
        }
        if i == 1 {
            turned = state.pose.yaw();
            assert!(turned > 0.);
        }
    }
    assert!(state.pose.yaw() < turned);
    assert!(prediction.sample().body.velocity[2] > 0.);
}

#[test]
fn first_assist_debits_once_and_the_next_step_uses_remaining_fuel() {
    let map = road();
    let mut local = car(5_850);
    local.fuel_millijoules = 61_501;
    let mut prediction = solo(local);
    for (speed, fuel) in [(6_000, 61_501), (6_150, 1), (6_075, 1)] {
        assert_eq!(prediction.step(&map, gas()), Ok(None));
        let sample = prediction.sample();
        assert_eq!(sample.state.speed_mm_s(), speed);
        assert_eq!(sample.fuel_millijoules(), fuel);
    }
}

#[test]
fn look_only_does_not_consume_the_last_drive_and_leave_stays_reserved() {
    let map = road();
    let mut local = car(0);
    local.target.revision = MAX_REVISION - 2;
    let mut prediction = solo(local);
    let look = PlayerInput {
        jump: true,
        attack: true,
        pickup: true,
        ..gas()
    };
    assert_eq!(prediction.step(&map, look), Ok(None));
    let stationary = prediction.sample();
    assert_eq!(stationary.predicted_revision(), MAX_REVISION - 2);
    assert_eq!(stationary.view(), [look.yaw, look.pitch]);
    assert_eq!(stationary.body, body(local));

    local.speed_mm_s = drive::PEDAL_MM_S;
    let mut prediction = solo(local);
    let turn = PlayerInput {
        strafe: 1.,
        ..gas()
    };
    let near = Neighborhood {
        map: &map,
        actors: &[],
        vehicles: &[],
    };
    let direct = drive::step(
        &near,
        prediction.sample().state,
        local.validated_assembly().unwrap(),
        turn,
    )
    .unwrap();
    assert_eq!(direct.spent_millijoules, 61_500);
    assert_eq!(prediction.step(&map, turn), Ok(None));
    let last = prediction.sample();
    assert_eq!(last.predicted_revision(), MAX_REVISION - 1);
    assert_eq!(last.state, DriveState::parked(direct.state.pose));
    assert_ne!(last.state.pose.position(), local.anchor);
    assert_eq!(last.body.velocity, [0.; 3]);
    assert_eq!(last.body.position, direct.state.pose.driver_feet());
    assert_eq!(last.fuel_millijoules(), local.fuel_millijoules - 61_500);
    let again = PlayerInput {
        yaw: 2.,
        pitch: -1.,
        ..gas()
    };
    assert_eq!(prediction.step(&map, again), Ok(None));
    let parked = prediction.sample();
    assert_eq!(parked.view(), [2., -1.]);
    assert_eq!(parked.body, last.body);
    assert_eq!(parked.state, last.state);
    assert_eq!(parked.row.target, last.row.target);
    assert_eq!(
        parked.row.validated_assembly(),
        last.row.validated_assembly()
    );
}

#[test]
fn known_impact_breaks_axle_without_charge_including_on_last_drive() {
    let mut map = road();
    map.set([8, 4, 4], STONE);
    for revision in [7, MAX_REVISION - 2] {
        let mut local = car(drive::PEDAL_MM_S);
        local.anchor[2] = 6.2;
        local.durability[0] = Some(10);
        local.target.revision = revision;
        let mut prediction = solo(local);
        assert_eq!(
            prediction.step(&map, gas()),
            Ok(Some(Stop::Blocked(Blocked::Riser)))
        );
        let hit = prediction.sample();
        assert_eq!(hit.durability()[0], Some(0));
        assert_eq!(hit.predicted_revision(), revision + 1);
        assert_eq!(hit.fuel_millijoules(), local.fuel_millijoules);
        assert_eq!(hit.state.pose.position(), local.anchor);
        assert_eq!(hit.state.speed_mm_s(), 0);
        if revision == 7 {
            assert!(matches!(
                prediction.step(&map, gas()),
                Ok(Some(Stop::Disabled(_)))
            ));
            assert_eq!(prediction.sample(), hit);
        }
    }
}
