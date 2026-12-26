use super::*;

fn join(world: &mut VoxelWorld, id: u32, position: [f32; 3]) -> mpsc::Receiver<ServerMessage> {
    // Keep the live queue smaller than a streamed column.
    let (tx, rx) = mpsc::channel(4);
    world.register_at(id, tx, position).unwrap();
    rx
}

#[test]
fn paused_world_does_not_run_any_mutating_phase() {
    let mut world = VoxelWorld::fixture(1);
    let _rx = join(&mut world, 1, [30.5, 7., 30.5]);
    world.pickup_item(1, 0);
    world.unregister_player(1);
    world.dirty_chunks.insert([16, 0, 16]);
    let before = (world.tick, world.clock);

    assert!(settle(&mut world).is_none());
    assert_eq!((world.tick, world.clock), before);
    assert_eq!(world.ground.removed(), [1]);
    assert!(world.dirty_chunks.contains(&[16, 0, 16]));
}

#[test]
fn rejected_calendar_keeps_pending_work_and_input_unacknowledged() {
    let mut world = VoxelWorld::fixture(1);
    let rx = join(&mut world, 1, [30.5, 7., 30.5]);
    world.pickup_item(1, 0);
    let destination = [35.5, 7., 35.5];
    let player = world.players.get_mut(&1).unwrap();
    player.actions.teleport = Some(destination);
    player.actions.open_container = Some([26, 7, 30]);
    let body = player.character.body;
    let input = PlayerInput {
        forward: 1.,
        ..Default::default()
    };
    world.input(1, 1, input).unwrap();
    world.dirty_chunks.insert([16, 0, 16]);
    world.tick = i64::MAX as u64;
    let before = (world.tick, world.clock);

    assert!(settle(&mut world).is_none());
    assert_eq!((world.tick, world.clock), before);
    assert_eq!(world.ground.removed(), [1]);
    assert!(world.dirty_chunks.contains(&[16, 0, 16]));
    let player = &world.players[&1];
    assert_eq!(player.actions.teleport, Some(destination));
    assert_eq!(player.actions.open_container, Some([26, 7, 30]));
    assert_eq!(player.character.body, body);
    assert_eq!(player.connection.inputs.last_seq, 0);
    assert_eq!(player.connection.inputs.inbox, [(1, input)]);
    assert!(rx.is_empty());
}

#[test]
fn teleport_streams_before_edits_and_equipment_can_drop_the_last_peer_before_motion() {
    let mut world = VoxelWorld::fixture(1);
    let (tx, mut rx) = mpsc::channel(SECTIONS_PER_COLUMN + 2);
    let uuid = [1; 16];
    world
        .register_profile(1, uuid, "walker".into(), tx)
        .unwrap();
    let destination = [35.5, 7., 35.5];
    let player = world.players.get_mut(&1).unwrap();
    player.character.body.position = [30.5, 7., 30.5];
    player.actions.teleport = Some(destination);
    let input = PlayerInput {
        forward: 1.,
        ..Default::default()
    };
    world.input(1, 1, input).unwrap();
    let edits = [[32, 0, 32], [32, 16, 32]];
    world.dirty_chunks.extend(edits);

    // Both edits fit after the new subscription. Equipment cannot enqueue,
    // so the offline record must reflect the teleport but no walking.
    assert_eq!(settle(&mut world), Some(Vec::new()));
    assert!(world.players.is_empty());
    assert_eq!(world.saved_players[&uuid].pos, destination.map(f64::from));
    let column = (0..WORLD_HEIGHT)
        .step_by(CHUNK_EDGE as usize)
        .map(|y| [32, y, 32]);
    for expected in column.chain(edits) {
        let ServerMessage::Chunk3d { origin, .. } = rx.try_recv().unwrap() else {
            panic!("expected terrain before equipment");
        };
        assert_eq!(origin, expected);
    }
    assert!(rx.is_empty());
    assert!(settle(&mut world).is_none());
}

#[test]
fn all_moves_precede_contested_pickup_and_lethal_swing_in_id_order() {
    let mut world = VoxelWorld::fixture(1);
    world.npcs.clear();
    world.tick = 29;
    let target = [30.5, 7., 30.5];
    assert_eq!(world.ground.items()[0].position, target);
    let zombie = world.spawn_test_npc(1, target);
    world.npcs.update(zombie, |npc| npc.actor.hp = 10);

    // The higher ID is already in pickup range and walks into the zombie.
    // The lower ID must first walk into range, then win the item and kill it.
    let _near = join(&mut world, 9, [31.15, 7., 30.5]);
    let _far = join(&mut world, 2, [30.5, 7., 32.55]);
    world
        .input(
            9,
            1,
            PlayerInput {
                strafe: -1.,
                pickup: true,
                ..Default::default()
            },
        )
        .unwrap();
    world
        .input(
            2,
            1,
            PlayerInput {
                forward: 1.,
                pickup: true,
                attack: true,
                ..Default::default()
            },
        )
        .unwrap();

    assert_eq!(settle(&mut world), Some(vec![2, 9]));
    let far = &world.players[&2];
    let near = &world.players[&9];
    assert_eq!(far.connection.inputs.last_seq, 1);
    assert_eq!(near.connection.inputs.last_seq, 1);
    assert!(!far.character.inventory.is_empty());
    assert!(near.character.inventory.is_empty());
    assert_eq!(world.ground.removed(), [1]);
    let gap = near.character.body.position[0] - target[0];
    assert!(
        (gap - 2. * exa_simulation::RADIUS).abs() < 0.01,
        "gap={gap}"
    );
    assert!(world.npcs.is_empty());
    assert_eq!(near.character.hp, 100);
}

#[test]
fn lethal_hits_retire_in_order_and_failed_cancellation_removes_only_its_recipient() {
    let mut world = VoxelWorld::fixture(1);
    world.mode = GameMode::Survival;
    world.npcs.clear();
    world.tick = 29;
    let mut peers = Vec::new();
    for (id, x) in [(9, 36.5), (2, 32.5)] {
        let (tx, rx) = mpsc::channel(4);
        world
            .register_profile(id, [id as u8; 16], format!("player{id}"), tx)
            .unwrap();
        peers.push(rx);
        let player = world.players.get_mut(&id).unwrap();
        player.character.body.position = [x, 7., 32.5];
        player.character.hp = 4;
        player.character.recovery.mine();
        player.start_rest(1).unwrap();
        world.input(id, 1, PlayerInput::default()).unwrap();
        world.input(id, 2, PlayerInput::default()).unwrap();
        world.spawn_test_npc(id, [x, 7., 33.5]);
    }

    // The open port survives the pre-movement broadcast. Its cancellation
    // after the lethal hit is the first required reply on the closed queue.
    let pump = crate::assembly::tests::device(1, EquipmentKind::Pump, [32, 7, 29]);
    world.terrain.equipment.insert(1, pump);
    world.players.get_mut(&2).unwrap().connection.pipe_reply = Some(PipeRouteReply {
        request_id: 1,
        stage: PipeRouteStage::Started,
        anchor: Some(PipeAnchor {
            id: 1,
            revision: 0,
            port: 0,
        }),
        message: String::new(),
    });
    let mut disconnected = world.watch_disconnect(2);
    drop(peers.pop().unwrap());

    assert_eq!(settle(&mut world), Some(vec![9]));
    assert!(disconnected.try_recv().is_ok());
    assert!(!world.players.contains_key(&2));
    assert_eq!(world.survival.lives[&[2; 16]].died_at, Some(world.clock));
    assert!(world.saved_players[&[2; 16]].inventory.is_empty());

    let retired = &world.players[&9];
    assert_eq!(retired.life_phase(), LifePhase::AwaitingSuccessor);
    assert_eq!(retired.connection.inputs.last_seq, 1);
    assert_eq!(retired.connection.inputs.received, 2);
    assert!(retired.connection.inputs.inbox.is_empty());
    assert!(retired.actions.timed.is_none());
    assert_eq!(retired.character.recovery.fatigue(), 3);
    let view = world.survival_view_for(9, retired).unwrap();
    let drops: Vec<_> = view
        .remains
        .iter()
        .map(|bag| (bag.id, bag.position[0]))
        .collect();
    assert_eq!(drops, [(1, 32.5), (2, 36.5)]);
}
