use super::*;

fn last(w: &VoxelWorld, id: u32) -> &str {
    &w.players[&id].actions.command_log.last().unwrap().text
}

#[test]
fn spawn_keeps_driver_at_seat_and_checkpoint_parkable() {
    let (mut w, _peer) = world();
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c3b3a-validation/worlds");
    std::fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = dir.path().join("world.bin");
    w.set_save_path(path.clone());
    board(&mut w, true);
    let row = w.frontier.fleet.driven_by(1).unwrap();
    let id = row.id;
    let pose = row.state.pose;
    let feet = pose.driver_feet();
    let destination = w.spawn_position(1).unwrap();
    assert_ne!(destination, feet);
    let frame = scene(&w).unwrap();
    let parked = w.frontier_snapshot().unwrap();
    assert!(w.checkpoint_snapshot().unwrap().is_some());
    let body = w.players[&1].character.body;
    assert_ne!(body.velocity, [0.; 3]);
    w.chat(1, " /spawn ".into()).unwrap();
    let row = w.frontier.fleet.driven_by(1).unwrap();
    assert_eq!((row.id, row.driver, row.state.pose), (id, Some(1), pose));
    assert_eq!(
        w.players[&1].character.body.position,
        feet,
        "spawn={destination:?}, reply={}, public_scene={:?}, checkpoint={:?}",
        last(&w, 1),
        scene(&w).err(),
        w.checkpoint_snapshot().err()
    );
    assert_eq!(w.players[&1].character.body, body);
    assert!(
        last(&w, 1).contains("先下车"),
        "Missing dismount requirement for spawn"
    );
    assert_eq!(scene(&w).unwrap(), frame);
    assert_eq!(w.frontier_snapshot().unwrap(), parked);
    w.save(&path).unwrap();
    assert_eq!(scene(&w).unwrap(), frame);
    let restored = VoxelWorld::load(&path).unwrap();
    assert_eq!(restored.frontier_snapshot().unwrap(), parked);
    let car = restored.frontier.fleet.get(id).unwrap();
    assert_eq!(car.driver, None);
    assert_eq!(car.state, drive::DriveState::parked(pose));
    let (walker, _) = restored.saved_players[&[1; 16]].restore().unwrap();
    assert_ne!(walker.position, feet);
    assert!(walker.grounded);
    assert_eq!(walker.velocity, [0.; 3]);
}

#[test]
fn private_rejections_leave_commands_and_pedestrian_chat_available() {
    let (mut w, _driver) = world();
    let _other = login(&mut w, 2);
    board(&mut w, false);
    let other_log = w.player_log(&w.players[&2]);
    w.chat(1, "/help".into()).unwrap();
    assert!(last(&w, 1).contains("/spawn"));
    assert!(!last(&w, 1).contains("/fly"));
    for command in ["/fly on", "/tp 500 90 500", "/industry kit"] {
        w.chat(1, command.into()).unwrap();
        assert!(
            last(&w, 1).contains("生存模式已禁用"),
            "Missing survival command restriction"
        );
    }
    let queued = PlayerInput {
        forward: 1.,
        ..Default::default()
    };
    w.input(1, 1, queued).unwrap();
    // Stale UI and command state are deliberate sentinels.
    let p = w.players.get_mut(&1).unwrap();
    p.actions.open_container = Some([26, 7, 30]);
    p.actions.container_error = "保留".into();
    let token = p.actions.sight_token.clone();
    let columns = w.terrain.columns();
    for deadline in [0, 123] {
        w.players.get_mut(&1).unwrap().actions.command_after = deadline;
        unchanged(&mut w, |w| w.chat(1, "/spawn".into()).unwrap());
        let p = &w.players[&1];
        assert!(
            last(&w, 1).contains("先下车"),
            "Missing dismount requirement"
        );
        assert_eq!(p.actions.command_after, deadline);
        assert_eq!(p.actions.open_container, Some([26, 7, 30]));
        assert!(
            p.actions.container_error == "保留",
            "Container feedback was overwritten"
        );
        assert!(std::sync::Arc::ptr_eq(&token, &p.actions.sight_token));
        assert!(!p.actions.flying && p.actions.teleport.is_none());
        assert_eq!(
            (p.connection.inputs.received, p.connection.inputs.last_seq),
            (1, 0)
        );
        assert_eq!(p.connection.inputs.inbox, [(1, queued)]);
        assert_eq!(w.terrain.columns(), columns);
    }
    assert_eq!(w.player_log(&w.players[&2]), other_log);
    w.chat(1, "路上小心".into()).unwrap();
    assert!(
        w.player_log(&w.players[&2]).last().unwrap().text == "Player 1: 路上小心",
        "Chat text changed in transit"
    );
    w.players.get_mut(&2).unwrap().character.body.position = [30.5, 7., 39.5];
    let destination = w.spawn_position(2).unwrap();
    assert_ne!(w.players[&2].character.body.position, destination);
    w.chat(2, "/spawn".into()).unwrap();
    assert_eq!(w.players[&2].character.body.position, destination);
    assert!(
        last(&w, 2).contains("已返回出生点"),
        "Missing return to spawn acknowledgement"
    );
}

#[test]
fn legacy_intent_is_consumed_once_before_warm_or_cold_travel() {
    for destination in [[28.5, 7., 32.5], [1600.5, 110., 1600.5]] {
        let (mut w, _peer) = world();
        let _other = login(&mut w, 2);
        let other_log = w.player_log(&w.players[&2]);
        w.players.get_mut(&1).unwrap().actions.teleport = Some(destination);
        board(&mut w, false);
        let columns = w.terrain.columns();
        let roads = w.road_occupancy();
        assert_eq!(w.terrain.nearby_known(destination), destination[0] < 100.);
        unchanged(&mut w, VoxelWorld::resume_teleports);
        assert!(w.players[&1].actions.teleport.is_none());
        assert_eq!(w.players[&1].actions.command_after, 0);
        let log = w.players[&1].actions.command_log.clone();
        assert_eq!(log.len(), 1);
        assert!(
            last(&w, 1).contains("先下车"),
            "Missing dismount requirement"
        );
        assert_eq!(w.player_log(&w.players[&2]), other_log);
        w.resume_teleports();
        leave(&mut w);
        let outside = w.players[&1].character.body;
        w.resume_teleports();
        assert_eq!(w.players[&1].character.body, outside);
        assert_eq!(w.players[&1].actions.command_log, log);
        assert_eq!(w.terrain.columns(), columns);
        assert_eq!(w.road_occupancy(), roads);
        w.chat(1, "/spawn".into()).unwrap();
        assert!(
            last(&w, 1).contains("已返回出生点"),
            "Missing return to spawn acknowledgement"
        );
    }
}

#[test]
fn skipped_driver_leaves_both_generation_slots_for_the_next_walker() {
    let (mut w, _driver) = world();
    let _other = login(&mut w, 2);
    board(&mut w, true);
    // Tick zero orders player 1 first. Warm only road planning, not terrain.
    assert_eq!(w.tick, 0);
    for (id, c) in [(1, 10), (2, 14)] {
        let x = (c * 16) as f32 + 0.5;
        w.players.get_mut(&id).unwrap().actions.teleport = Some([x, 110., x]);
        for first in [[c - 1, c - 1], [c, c - 1]] {
            assert!(!w.terrain.has_column(first));
            w.warm_region(first);
        }
    }
    let before = w.terrain.columns();
    w.resume_teleports();
    assert!(w.players[&1].actions.teleport.is_none());
    assert!(w.players[&2].actions.teleport.is_some());
    let added: Vec<_> = w.terrain.columns().difference(&before).copied().collect();
    assert_eq!(added, [[13, 13], [14, 13]]);
}

#[test]
fn sandbox_still_resumes_a_chat_teleport_and_can_return() {
    let mut w = VoxelWorld::fixture(12345);
    w.npcs.clear();
    let _peer = login(&mut w, 1);
    assert_eq!(w.mode, GameMode::Sandbox);
    let spawn = w.spawn_position(1).unwrap();
    w.chat(1, "/tp -200.5 110 300.5".into()).unwrap();
    assert!(w.players[&1].actions.teleport.is_some());
    w.finish_travel();
    assert_eq!(w.players[&1].character.body.position, [-200.5, 110., 300.5]);
    w.tick += 15;
    w.chat(1, "/spawn".into()).unwrap();
    assert_eq!(w.players[&1].character.body.position, spawn);
    w.tick += 15;
    w.chat(1, "/fly on".into()).unwrap();
    assert!(w.players[&1].actions.flying);
}
