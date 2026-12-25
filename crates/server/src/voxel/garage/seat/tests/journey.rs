use super::*;
use exa_protocol::community::{Action, Request};
use exa_protocol::vehicle::VehicleOperation;

fn frame(w: &VoxelWorld, peer: &mut Peer, id: u32, seq: u32) -> Snapshot3d {
    let mut received = None;
    while let Ok(message) = peer.try_recv() {
        if let ServerMessage::World3d(world_frame) = message {
            assert_eq!(
                world_frame.frontier.scene,
                w.public_scene(id, &world_frame.snapshot.actors).unwrap()
            );
            let s = world_frame.snapshot;
            assert!(received.replace(s).is_none());
        }
    }
    let s = received.unwrap();
    let p = &w.players[&id];
    assert_eq!(s.seq, seq);
    assert_eq!(s.body, p.character.body);
    assert_eq!(s.inventory, p.character.inventory);
    let scene = w.public_scene(id, &s.actors).unwrap();
    let row = scene.vehicle(1).unwrap();
    assert_eq!(row.target, target(w));
    assert_eq!(row.anchor, car(w).state.pose.position());
    assert_eq!(row.speed_mm_s, car(w).state.speed_mm_s());
    assert_eq!(row.driver.map(|d| d.player_id), car(w).driver);
    if let Some(d) = row.driver {
        let actor = s.actors.iter().find(|a| a.id == d.player_id).unwrap();
        assert_eq!(actor.position, car(w).state.pose.driver_feet());
        assert_eq!(
            (d.yaw, d.pitch),
            (w.players[&1].character.yaw, w.players[&1].character.pitch)
        );
    }
    s
}

fn gas() -> PlayerInput {
    PlayerInput {
        forward: 1.,
        yaw: 0.7,
        pitch: -0.1,
        ..Default::default()
    }
}

fn brake() -> PlayerInput {
    PlayerInput {
        jump: true,
        ..gas()
    }
}

#[test]
fn live_board_blocks_spawn_claim_and_reachable_chest_until_leave() {
    let (mut w, mut peer) = world();
    // Above the chassis and on the preferred exit side. Prove reach from
    // the actual moving seat, then use the same chest after a real Leave.
    let position = [40, 8, 30];
    w.terrain.set(position, CHEST);
    let chest = ContainerSnapshot {
        position,
        revision: 9,
        items: vec![],
    };
    w.containers.insert(position, chest.clone());
    inspect(&mut w, 1);
    let enter = board(&w);
    switch(&mut w, enter);
    let generation = w.players[&1].character.life.generation;
    w.input_for_life(1, generation, 1, gas()).unwrap();
    w.input_for_life(1, generation, 2, gas()).unwrap();
    w.tick();
    let first = frame(&w, &mut peer, 1, 1);
    let needs = first.survival.unwrap().needs;
    assert!(needs.near_spawn && needs.claim_in == 0);
    let row = car(&w);
    let state = row.state;
    assert!(state.speed_mm_s() > 0);
    assert_eq!(first.body.position, state.pose.driver_feet());
    assert_ne!(w.spawn_position(1).unwrap(), first.body.position);
    assert!(w
        .frontier
        .container_reachable(w.mode, 1, &w.terrain, first.body.position, position));
    let facts = w.frontier_snapshot().unwrap();
    let claim = NeedsRequest {
        player_id: 1,
        generation,
        request_id: 1,
        revision: first.inventory.revision,
        action: NeedsAction::Claim,
    };
    let open = ContainerCommand::Open { position };
    let deposit = ContainerCommand::Transfer {
        position,
        revision: chest.revision,
        inventory_revision: first.inventory.revision,
        slot: 2,
        target: None,
        quantity: 1,
        deposit: true,
    };
    w.chat(1, "/spawn".into()).unwrap();
    w.needs_request(1, claim.clone());
    w.container_command(1, open.clone());
    assert!(w.players[&1].actions.open_container.is_none());
    assert!(
        w.players[&1].actions.container_error.contains("先下车"),
        "Missing dismount requirement in container"
    );
    w.container_command(1, deposit.clone());
    let p = &w.players[&1];
    assert_eq!(p.character.body, first.body);
    assert!(p.actions.teleport.is_none() && p.actions.command_after == 0);
    assert_eq!(p.connection.inputs.inbox, [(2, gas())]);
    assert_eq!(p.character.inventory, first.inventory);
    assert_eq!(w.containers[&position], chest);
    assert_eq!(w.frontier_snapshot().unwrap(), facts);
    assert_eq!(w.frontier.fleet.driven_by(1).unwrap().state, state);
    assert!(!w.take_survival_dirty());
    w.tick();
    let moving = frame(&w, &mut peer, 1, 2);
    assert_eq!(car(&w).driver, Some(1));
    assert!(car(&w).state.speed_mm_s() > state.speed_mm_s());
    assert_ne!(moving.body.position, first.body.position);
    assert_eq!(moving.body.position, car(&w).state.pose.driver_feet());
    assert!(
        moving.log.last().unwrap().text.contains("先下车"),
        "Missing dismount requirement in log"
    );
    let denied = moving.survival.unwrap().needs;
    assert_eq!((denied.request_id, denied.claim_in), (1, 0));
    assert!(
        denied.feedback.contains("先下车"),
        "Missing dismount requirement in feedback"
    );
    assert!(
        moving.container.is_none() && moving.container_error.contains("先下车"),
        "Chest remained open or omitted the dismount warning"
    );
    assert_eq!(moving.inventory, first.inventory);
    assert_eq!(w.vehicle_result(1).unwrap().request_id, enter.request_id);

    w.input_for_life(1, generation, 3, brake()).unwrap();
    w.tick();
    let stopped = frame(&w, &mut peer, 1, 3);
    assert_eq!(stopped.body.velocity, [0.; 3]);
    assert_eq!(car(&w).driver, Some(1));
    let leave = request(&w, 1, LEAVE);
    switch(&mut w, leave);
    let parked = w.frontier.fleet.snapshot();
    w.needs_request(1, claim.clone());
    assert_eq!(w.players[&1].character.inventory, first.inventory);
    w.container_command(1, open);
    assert_eq!(w.players[&1].actions.open_container, Some(position));
    w.container_command(1, deposit);
    let stored = &w.containers[&position];
    assert_eq!(stored.revision, 10);
    assert_eq!(stored.items.len(), 1);
    assert_eq!(stored.items[0].item_id, DRINK);
    assert_eq!(stored.items[0].quantity, 1);
    let bag = &w.players[&1].character.inventory;
    assert_eq!(bag.revision, first.inventory.revision + 1);
    assert_eq!(bag.slots[2].as_ref().unwrap().quantity, 1);
    let revision = bag.revision;
    w.container_command(1, ContainerCommand::Close);
    w.needs_request(
        1,
        NeedsRequest {
            request_id: 2,
            revision,
            ..claim
        },
    );
    let spawn = w.spawn_position(1).unwrap();
    w.chat(1, "/spawn".into()).unwrap();
    assert_eq!(w.players[&1].character.body.position, spawn);
    w.input_for_life(1, generation, 4, PlayerInput::default())
        .unwrap();
    w.tick();
    let walking = frame(&w, &mut peer, 1, 4);
    assert_eq!(w.frontier.fleet.snapshot(), parked);
    assert_eq!(car(&w).driver, None);
    assert_eq!(walking.inventory.revision, revision + 1);
    assert_eq!(walking.inventory.slots[2].as_ref().unwrap().quantity, 2);
    let granted = walking.survival.unwrap().needs;
    assert_eq!((granted.request_id, granted.claim_in), (2, 1800));
}

#[test]
fn two_peers_cross_gaps_without_false_acks_replays_or_walking_actions() {
    let (mut w, mut a) = world();
    let mut b = login(&mut w, 2);
    inspect(&mut w, 1);
    let dialogue = Request {
        player_id: 1,
        generation: 1,
        request_id: 41,
        yaw: 0.,
        pitch: 0.,
        action: Action::View { id: 0x8200_0001 },
    };
    w.community_command(1, dialogue);
    assert_eq!(w.community_receipt(1).unwrap().request_id, 41);
    let old = PlayerInput {
        pickup: true,
        attack: true,
        yaw: -1.,
        ..gas()
    };
    queue(&mut w, 1, old);
    queue(&mut w, 1, old);
    queue(&mut w, 2, gas());
    let enter = board(&w);
    switch(&mut w, enter);
    assert_eq!(w.players[&2].connection.inputs.inbox.len(), 1);
    assert!(w.vehicle_result(2).is_none() && w.community_receipt(2).is_none());
    assert!(w.vehicle_cargo(1).is_none());
    let other = w.players[&2].character.body.position;
    w.tick();
    assert_eq!(car(&w).state.pose.position(), PARK);
    assert_eq!(w.players[&1].character.yaw, 0.);
    assert_ne!(w.players[&2].character.body.position, other);
    frame(&w, &mut a, 1, 0);
    frame(&w, &mut b, 2, 1);

    assert!(w.input(1, 2, old).is_err());
    queue(&mut w, 1, gas());
    w.vehicle_command(1, enter);
    assert_eq!(w.players[&1].connection.inputs.inbox, [(3, gas())]);
    w.tick();
    frame(&w, &mut a, 1, 3);
    frame(&w, &mut b, 2, 1);
    assert_eq!(car(&w).state.speed_mm_s(), 150);
    assert_ne!(car(&w).state.pose.position(), PARK);
    assert!(!w.take_survival_dirty());

    queue(&mut w, 1, brake());
    let moving = request(&w, 1, LEAVE);
    reject(&mut w, moving);
    w.tick();
    frame(&w, &mut a, 1, 4);
    frame(&w, &mut b, 2, 1);
    assert_eq!(car(&w).state.speed_mm_s(), 0);
    assert!(!w.take_survival_dirty());
    queue(&mut w, 1, old);
    queue(&mut w, 1, old);
    queue(&mut w, 2, brake());
    let leave = request(&w, 1, LEAVE);
    switch(&mut w, leave);
    let feet = w.players[&1].character.body.position;
    let bag = w.players[&1].character.inventory.clone();
    w.ground.items_for_test_mut()[0].position = feet;
    let count = w.ground.items_for_test_mut().len();
    let parked = w.frontier.fleet.snapshot();
    w.tick();
    frame(&w, &mut a, 1, 4);
    frame(&w, &mut b, 2, 2);
    assert_eq!(w.players[&1].character.body.position[0], feet[0]);
    assert_eq!(w.players[&1].character.body.position[2], feet[2]);
    assert_eq!(w.players[&1].character.yaw, gas().yaw);
    assert!(w.input(1, 6, old).is_err());
    let walk = PlayerInput {
        yaw: std::f32::consts::FRAC_PI_2,
        ..gas()
    };
    queue(&mut w, 1, walk);
    w.vehicle_command(1, leave);
    w.vehicle_command(1, enter);
    assert_eq!(w.vehicle_result(1).unwrap().request_id, leave.request_id);
    assert_eq!(w.players[&1].connection.inputs.inbox, [(7, walk)]);
    w.tick();
    frame(&w, &mut a, 1, 7);
    frame(&w, &mut b, 2, 2);
    assert!(w.players[&1].character.body.position[0] > feet[0]);
    assert!(w.players[&1].connection.inputs.inbox.is_empty());
    w.tick();
    frame(&w, &mut a, 1, 7);
    frame(&w, &mut b, 2, 2);
    assert_eq!(w.frontier.fleet.snapshot(), parked);
    assert_eq!(w.players[&1].character.inventory, bag);
    assert_eq!(w.players[&1].actions.attack_tick, 0);
    assert_eq!(w.ground.items_for_test().clone().len(), count);
    assert_eq!(w.ground.items_for_test().clone()[0].position, feet);
    assert_eq!(w.community_receipt(1).unwrap().request_id, 41);
    assert!(w.vehicle_result(2).is_none());
}

fn reload(w: &VoxelWorld) {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c3b3b-validation/worlds");
    std::fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = dir.path().join("world3d.bin");
    let before = w.frontier_snapshot().unwrap();
    let live = car(w);
    let expected = if live.driver.is_some() {
        exit(w).unwrap()
    } else {
        w.players[&1].character.body.position
    };
    w.save(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let data: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
    assert_eq!(data.version, 29);
    assert!(data.frontier.is_some());
    let mut loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(loaded.frontier_snapshot().unwrap(), before);
    assert_eq!(car(&loaded).state.pose, live.state.pose);
    assert_eq!(car(&loaded).state.speed_mm_s(), 0);
    assert_eq!(car(&loaded).driver, None);
    let _rx = login(&mut loaded, 1);
    assert!(loaded.frontier.fleet.driven_by(1).is_none());
    let p = &loaded.players[&1];
    assert_eq!(
        p.character.body,
        Body {
            position: expected,
            grounded: true,
            velocity: [0.; 3]
        }
    );
    assert_eq!(
        p.character.inventory.slots,
        w.players[&1].character.inventory.slots
    );
    assert!(loaded.vehicle_result(1).is_none());
    assert!(loaded.vehicle_cargo(1).is_none());
    let tool = live.cargo[8].as_ref().unwrap().instance.unwrap();
    assert_eq!(loaded.frontier.fleet.tool_owner(&tool.uuid), Some(live.id));
    assert_eq!(car(&loaded).cargo, live.cargo);
    assert_eq!(loaded.frontier.energy, w.frontier.energy);
}

#[test]
fn v29_motion_parked_seat_and_live_leave_preserve_owners_and_fuel() {
    let (mut w, mut rx) = world();
    inspect(&mut w, 1);
    w.players.get_mut(&1).unwrap().character.inventory.slots[9] = Some(InventoryEntry {
        item_id: "exa:plank".into(),
        quantity: 1,
        instance: None,
    });
    for operation in [
        VehicleOperation::LoadFuel { source: 9 },
        VehicleOperation::Deposit {
            from: 0,
            cargo_slot: 8,
            quantity: 1,
        },
    ] {
        let req = request(
            &w,
            1,
            VehicleAction::Operate {
                target: target(&w),
                inventory_revision: w.players[&1].character.inventory.revision,
                operation,
            },
        );
        w.vehicle_command(1, req);
        assert!(w.vehicle_result(1).unwrap().success);
        w.tick += 6;
    }
    assert_eq!(w.frontier.energy.loaded_mj(), 60_000_000);
    inspect(&mut w, 1);
    let req = board(&w);
    switch(&mut w, req);
    queue(&mut w, 1, gas());
    w.tick();
    frame(&w, &mut rx, 1, 1);
    assert!(car(&w).state.speed_mm_s() > 0);
    let state = car(&w).state;
    reload(&w);
    assert_eq!(car(&w).state, state);
    assert_eq!(car(&w).driver, Some(1));
    queue(&mut w, 1, brake());
    w.tick();
    frame(&w, &mut rx, 1, 2);
    assert_eq!(car(&w).state.speed_mm_s(), 0);
    reload(&w);
    let leave = request(&w, 1, LEAVE);
    switch(&mut w, leave);
    reload(&w);
}
