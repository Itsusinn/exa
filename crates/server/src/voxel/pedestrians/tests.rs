use crate::voxel::*;
use exa_model::vehicle::VehicleSlot;
use exa_simulation::{vehicle::VehiclePose, Mobility, RADIUS};
use fleet::{Change, VehicleId};
use std::f32::consts::FRAC_PI_4;

mod destinations;
mod residents;

const START: [f32; 3] = [28.5, 7., 32.5];
const PARK: [f32; 3] = [32.5, 7., 32.5];
const UUID: [u8; 16] = [7; 16];
type Receiver = mpsc::Receiver<ServerMessage>;

fn login(w: &mut VoxelWorld) -> Receiver {
    // Too small for a streamed column. Drain live snapshots each tick.
    let (tx, rx) = mpsc::channel(4);
    w.register_profile(1, UUID, "walker".into(), tx).unwrap();
    rx
}

fn world(mode: GameMode) -> (VoxelWorld, Receiver) {
    let mut w = VoxelWorld::fixture(12345);
    w.mode = mode;
    w.npcs.clear();
    w.spawn_sites = vec![START];
    let rx = login(&mut w);
    assert_eq!(w.players[&1].character.body.position, START);
    (w, rx)
}

#[test]
fn each_sweep_sees_prior_moves_and_removals_without_stale_neighbors() {
    let (mut w, _rx) = world(GameMode::Sandbox);
    let body = w.players[&1].character.body;
    let near = [30., 7., 32.5];
    let moved = [27.5, 7., 32.5];
    let h = w.spawn_test_npc(3, near);
    let id = w.npcs.npc(h).actor.id;
    let mut occupants = super::Occupants::capture(&w);
    let first = occupants.obstacles_for(&w.npcs, 1, &body);
    assert_eq!(first, [near]);
    let storage = first.as_ptr();
    occupants.move_player(1, [29., 7., 32.5]);
    let npc_body = w.npcs.npc(h).body;
    assert_eq!(
        occupants.obstacles_for(&w.npcs, id, &npc_body),
        [[29., 7., 32.5]]
    );
    w.npcs.update(h, |npc| npc.body.position = moved);
    let updated = occupants.obstacles_for(&w.npcs, 1, &body);
    assert_eq!(updated, [moved]);
    assert_eq!(updated.as_ptr(), storage);
    w.npcs.despawn(h);
    assert!(occupants.obstacles_for(&w.npcs, 1, &body).is_empty());
}

fn right() -> PlayerInput {
    PlayerInput {
        strafe: 1.,
        ..Default::default()
    }
}

fn tick(w: &mut VoxelWorld, rx: &mut Receiver) -> Body {
    w.tick();
    let mut snapshot = None;
    while let Ok(message) = rx.try_recv() {
        if let ServerMessage::World3d(world_frame) = message {
            let frame = world_frame.snapshot;
            assert!(snapshot.replace(frame).is_none());
        }
    }
    let frame = snapshot.unwrap();
    let p = &w.players[&1];
    assert_eq!(frame.seq, p.connection.inputs.last_seq);
    assert_eq!(frame.body, p.character.body);
    assert!(!w.frontier_occupied(frame.body.position));
    frame.body
}

// Legacy sandbox collision rigs deliberately stage an impossible driver.
// Retain their physical and FIFO assertions, and verify the scene is rejected.
fn move_with_invalid_driver(w: &mut VoxelWorld, input: PlayerInput) -> Body {
    let seq = w.players[&1].connection.inputs.received + 1;
    w.input(1, seq, input).unwrap();
    let frame = w.rejected_step(1);
    assert_eq!(frame.seq, seq);
    assert_eq!(w.players[&1].connection.inputs.last_seq, seq);
    assert_eq!(frame.body, w.players[&1].character.body);
    assert!(!w.frontier_occupied(frame.body.position));
    frame.body
}

fn move_once(w: &mut VoxelWorld, rx: &mut Receiver, input: PlayerInput) -> Body {
    let seq = w.players[&1].connection.inputs.received + 1;
    w.input(1, seq, input).unwrap();
    let body = tick(w, rx);
    assert_eq!(w.players[&1].connection.inputs.last_seq, seq);
    body
}

fn park(w: &mut VoxelWorld, at: [f32; 3], yaw: f32) -> VehicleId {
    let pose = VehiclePose::new(at, yaw).unwrap();
    w.frontier
        .fleet
        .create(pose, &w.terrain, &[w.players[&1].character.body.position])
        .unwrap()
}

fn change(w: &mut VoxelWorld, id: VehicleId, action: Change) {
    let fleet = &mut w.frontier.fleet;
    let revision = fleet.get(id).unwrap().revision;
    fleet
        .replace(
            id,
            revision,
            action,
            &w.terrain,
            &[w.players[&1].character.body.position],
        )
        .unwrap();
}

fn board(w: &mut VoxelWorld, id: VehicleId) {
    for slot in VehicleSlot::ALL {
        let v = w.frontier.fleet.get(id).unwrap();
        let mut assembly = v.assembly;
        assembly
            .install(v.service_context(), slot, slot.part())
            .unwrap();
        change(w, id, Change::Service(assembly));
    }
    change(w, id, Change::Board(2));
}

fn round_trip(w: &VoxelWorld) {
    let dir = crate::test_dir("r7-c3a1-validation/worlds");
    let path = dir.path().join("world3d.bin");
    let entities = w.captured_entities().unwrap();
    let frontier = w.frontier_snapshot().unwrap();
    let feet = w.players[&1].character.body.position;
    w.save(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let manifest: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
    assert_eq!(manifest.version, 29);
    assert!(manifest.frontier.is_some());
    let mut loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(loaded.captured_entities().unwrap(), entities);
    assert_eq!(loaded.frontier_snapshot().unwrap(), frontier);
    assert_eq!(loaded.saved_players[&UUID].pos, feet.map(f64::from));
    let _rx = login(&mut loaded);
    assert_eq!(loaded.players[&1].character.body.position, feet);
    assert!(!loaded.frontier_occupied(feet));
    eprintln!("v29 rejoin feet={feet:?}, zombies={}", entities.len());
}

#[test]
fn fifo_and_wounded_walk_match_legacy_steps_until_contact() {
    for damage in [0, 80] {
        let (mut w, mut rx) = world(GameMode::Survival);
        let p = w.players.get_mut(&1).unwrap();
        let leg = &mut p.character.injuries.wounds[BodyPart::LeftLeg as usize];
        leg.damage = damage;
        leg.bandaged = damage != 0;
        let mobility = Mobility::from_wounds(&p.character.injuries.wounds);
        let mut expected = p.character.body;
        for seq in 1..=12 {
            w.input(
                1,
                seq,
                PlayerInput {
                    pitch: seq as f32 / 100.,
                    ..right()
                },
            )
            .unwrap();
        }
        for seq in 1..=12 {
            exa_simulation::step_player_with_mobility(
                &mut expected,
                right(),
                false,
                &w.terrain,
                &[],
                mobility,
            );
            assert_eq!(tick(&mut w, &mut rx), expected);
            let p = &w.players[&1];
            assert_eq!(p.connection.inputs.last_seq, seq);
            assert_eq!(p.connection.inputs.inbox.len(), (12 - seq) as usize);
            assert_eq!(p.character.pitch, seq as f32 / 100.);
        }
        assert_eq!(w.players[&1].character.recovery.fatigue(), 1);
        let dx = expected.position[0] - START[0];
        eprintln!("FIFO seq=12 damage={damage} dx={dx}");
        assert!((dx - if damage == 0 { 1.68 } else { 1.2768 }).abs() < 0.01);
        let id = park(&mut w, PARK, 0.);
        for _ in 0..30 {
            move_once(&mut w, &mut rx, right());
        }
        let edge = w.frontier.fleet.get(id).unwrap().state.pose.bounds().min[0];
        assert!((w.players[&1].character.body.position[0] + RADIUS - edge).abs() < 0.01);
        w.frontier.fleet.recover(id, 1).unwrap();
        assert!(move_once(&mut w, &mut rx, right()).position[0] + RADIUS > edge);
    }
}

#[test]
fn rotated_frame_crossing_negative_seam_blocks_and_releases() {
    let (mut w, mut rx) = world(GameMode::Sandbox);
    for x in [-2, -1] {
        w.ensure_column([x, 1]).unwrap();
    }
    for x in -22..=-11 {
        for z in 23..=27 {
            w.terrain.set([x, 109, z], STONE);
        }
    }
    w.players.get_mut(&1).unwrap().character.body.position = [-20., 110., 25.5];
    let id = park(&mut w, [-15.75, 110., 25.5], FRAC_PI_4);
    let edge = w.frontier.fleet.get(id).unwrap().state.pose.bounds().min[0];
    assert!(edge < -17.);
    for _ in 0..36 {
        move_once(&mut w, &mut rx, right());
    }
    assert!((w.players[&1].character.body.position[0] + RADIUS - edge).abs() < 0.01);
    eprintln!(
        "negative seam edge={edge} blocked={:?}",
        w.players[&1].character.body
    );
    w.frontier.fleet.recover(id, 1).unwrap();
    for _ in 0..16 {
        move_once(&mut w, &mut rx, right());
    }
    assert!(w.players[&1].character.body.position[0] > -16.);
    eprintln!("negative seam released={:?}", w.players[&1].character.body);
}

#[test]
fn jumping_and_falling_onto_roof_allow_contact_and_checkpoint() {
    for falling in [false, true] {
        let (mut w, mut rx) = world(GameMode::Survival);
        park(&mut w, PARK, 0.);
        let roof = [PARK[0], 8.25, PARK[2]];
        assert!(!w.frontier_occupied(roof));
        assert!(w.frontier_occupied([PARK[0], 8.2499, PARK[2]]));
        let body = &mut w.players.get_mut(&1).unwrap().character.body;
        if falling {
            body.position = [PARK[0], 12., PARK[2]];
            body.grounded = false;
            body.velocity[1] = -20.;
        } else {
            body.position = [PARK[0], 7., PARK[2] + 1.55];
        }
        for i in 0..18 {
            let input = PlayerInput {
                forward: if falling { 0. } else { 1. },
                jump: !falling && i == 0,
                ..Default::default()
            };
            move_once(&mut w, &mut rx, input);
        }
        let p = &w.players[&1];
        assert!(p.character.body.grounded && (p.character.body.position[1] - roof[1]).abs() < 0.01);
        if !falling {
            assert!(p.character.recovery.fatigue() >= 2);
        }
        round_trip(&w);
    }
}

#[test]
fn flying_over_frame_hits_only_the_seated_driver() {
    let (mut w, mut rx) = world(GameMode::Sandbox);
    let id = park(&mut w, PARK, 0.);
    board(&mut w, id);
    let p = w.players.get_mut(&1).unwrap();
    p.actions.flying = true;
    p.character.body.position[1] = 8.5;
    let input = PlayerInput {
        sprint: true,
        ..right()
    };
    for _ in 0..14 {
        move_with_invalid_driver(&mut w, input);
        assert!(rx.is_empty());
    }
    let x = w.players[&1].character.body.position[0];
    assert!((PARK[0] - x - 2. * RADIUS).abs() < 0.01);
    change(&mut w, id, Change::Leave(2));
    for _ in 0..4 {
        move_once(&mut w, &mut rx, input);
    }
    assert!(w.players[&1].character.body.position[0] > PARK[0]);
    round_trip(&w);
}

#[test]
fn scheduled_pursuit_passes_the_empty_lane_but_stops_at_the_car() {
    for blocked in [false, true] {
        let (mut w, mut rx) = world(GameMode::Survival);
        if blocked {
            park(&mut w, PARK, 0.);
        }
        let h = w.spawn_test_npc(3, [36.5, 7., PARK[2]]);
        // The parked frame hides the walker. Give both lanes the same real
        // swing sound so the blocked zombie still tests movement up to contact.
        w.players.get_mut(&1).unwrap().swing(w.tick);
        for _ in 0..110 {
            tick(&mut w, &mut rx);
            let pos = w.npcs.npc(h).body.position;
            assert!(!w.frontier_occupied(pos));
        }
        let x = w.npcs.npc(h).body.position[0];
        eprintln!("pursuit tick=110 blocked={blocked} zombie_x={x}");
        if blocked {
            assert!((x - PARK[0] - 0.7 - RADIUS).abs() < 0.01);
            for _ in 0..30 {
                move_once(&mut w, &mut rx, right());
            }
            assert!(
                (w.players[&1].character.body.position[0] + RADIUS + 0.7 - PARK[0]).abs() < 0.01
            );
            round_trip(&w);
        } else {
            assert!(x < PARK[0] - 0.5);
        }
    }
}

#[test]
fn walking_peer_blocks_until_fleet_takes_over_its_occupancy() {
    let (mut w, mut rx) = world(GameMode::Sandbox);
    let id = park(&mut w, PARK, 0.);
    let (tx, mut peer) = mpsc::channel(4);
    let old = [30.5, 7., PARK[2]];
    w.register_at(2, tx, old).unwrap();
    let forward = PlayerInput {
        yaw: std::f32::consts::FRAC_PI_2,
        forward: 1.,
        ..Default::default()
    };
    for _ in 0..18 {
        move_once(&mut w, &mut rx, forward);
        while peer.try_recv().is_ok() {}
    }
    let p = &w.players[&1];
    assert_eq!(p.character.yaw, forward.yaw);
    assert!((old[0] - p.character.body.position[0] - 2. * RADIUS).abs() < 0.01);

    // Deliberately leave the old player feet in the lane to detect a second
    // obstacle. A real driving branch will publish the seat pose separately.
    board(&mut w, id);
    for _ in 0..18 {
        move_with_invalid_driver(&mut w, forward);
        assert!(rx.is_empty() && peer.is_empty());
    }
    let x = w.players[&1].character.body.position[0];
    assert!((PARK[0] - x - 0.7 - RADIUS).abs() < 0.01);
    assert!(w.players.contains_key(&2));
    change(&mut w, id, Change::Leave(2));
}

#[test]
fn authority_and_replay_agree_after_profile_restore_and_during_walking() {
    use exa_simulation::vehicle::pedestrian::{FrontierObstacles, VehicleObstacles};

    for restored in [true, false] {
        let (mut w, mut rx) = world(GameMode::Survival);
        let mut at = PARK;
        if restored {
            // A parked vehicle must pass real Fleet support checks. Its
            // platform, not an unsupported chassis, is the first ceiling.
            for x in 31..=33 {
                for z in 31..=33 {
                    w.terrain.set([x, 11, z], STONE);
                }
            }
            at[1] = 12.;
            w.players.get_mut(&1).unwrap().character.body = Body {
                position: [PARK[0], 7.1, PARK[2]],
                velocity: [0., 100., 0.],
                ..Default::default()
            };
            w.unregister_player(1);
            rx = login(&mut w);
            assert_eq!(w.players[&1].character.body.velocity[1], 100.);
        }
        let id = park(&mut w, at, 0.);
        let pose = w.frontier.fleet.get(id).unwrap().state.pose;
        let snapshot = VehicleObstacles::new([(pose, false)]).unwrap();
        let mut replay = w.players[&1].character.body;
        for i in 0..32 {
            let input = if restored {
                PlayerInput::default()
            } else {
                right()
            };
            let actual = move_once(&mut w, &mut rx, input);
            exa_simulation::step_player_with_frontier(
                &mut replay,
                input,
                false,
                &w.terrain,
                &[],
                Mobility::default(),
                FrontierObstacles {
                    vehicles: &snapshot,
                    residents: &[],
                },
            );
            assert_eq!(actual, replay, "restored={restored}, tick={i}");
            if matches!(i, 0 | 1 | 31) {
                eprintln!("replay matched restored={restored} tick={i} {actual:?}");
            }
            if restored && i == 0 {
                assert!((actual.position[1] + exa_simulation::HEIGHT - 11.).abs() < 0.01);
                assert!(actual.velocity[1].abs() < 0.01);
            }
            if restored && i == 1 {
                assert!(actual.velocity[1] < 0.);
            }
        }
        if restored {
            assert!(replay.grounded && (replay.position[1] - 7.).abs() < 0.01);
        } else {
            assert!((replay.position[0] + RADIUS - pose.bounds().min[0]).abs() < 0.01);
        }
    }
}
