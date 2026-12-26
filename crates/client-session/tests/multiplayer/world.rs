//! Movement, sandbox commands, chat and block editing across clients.
use super::*;
use tokio::sync::oneshot;

#[tokio::test]
async fn player_commands_sync_flight_teleport_and_private_feedback_over_quic() {
    struct Diagnostics {
        stage: &'static str,
        commander: String,
        observer: String,
    }
    let started = std::time::Instant::now();
    let diagnostics = Arc::new(std::sync::Mutex::new(Diagnostics {
        stage: "starting",
        commander: String::new(),
        observer: String::new(),
    }));
    macro_rules! stage {
        ($name:literal) => {{
            diagnostics.lock().unwrap().stage = $name;
            eprintln!(
                "COMMAND_STAGE {:.3}s {}",
                started.elapsed().as_secs_f64(),
                $name
            );
        }};
    }
    fn model_summary(model: &exa_client_state::voxel::Client3d) -> String {
        format!(
            "pos={:?} ready={} flying={} near={} nearby_known={} far={} epoch={} log={:?}",
            model.body.position,
            model.ready,
            model.flying,
            model.terrain.blocks.len(),
            model.terrain.nearby_known(model.body.position),
            model.distant.tiles.len(),
            model.distant.epoch,
            model.log
        )
    }
    tokio::time::timeout(Duration::from_secs(20), async {
        stage!("creating authority");
        let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
        let (address, cert, server) = loopback::Server::start(manager);
        let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
        let source = online::Connection::new();
        let (mut send, mut recv) = c1.open_bi().await.unwrap();
        let welcome = login_welcome(&mut send, &mut recv, "Commander").await;
        let id = welcome_player(&welcome);
        let mut model = exa_client_state::voxel::Client3d::default();
        online::receive(&mut model, source, welcome);
        let initial = online_snapshot(&mut model, source, &mut recv, 0).await;
        let initial_spawn = initial.body.position;
        let zombies = |actors: &[Actor3d]| {
            assert!(actors.windows(2).all(|pair| pair[0].id < pair[1].id));
            actors.iter().filter(|a| a.kind == 1).map(|a| a.id).collect::<Vec<_>>()
        };
        let initial_ids = zombies(&initial.actors);
        assert_eq!(initial_ids.len(), 3);
        let observer_ids = initial_ids.clone();
        diagnostics.lock().unwrap().commander = format!("id={id} initial_spawn={initial_spawn:?}");
        stage!("commander logged in; connecting observer");
        let (_e2, c2) = connect_endpoint(address, cert).await.unwrap();
        let (mut send2, mut recv2) = c2.open_bi().await.unwrap();
        login(&mut send2, &mut recv2, "Observer").await;
        stage!("observer logged in; enabling flight");
        // Keep the observer receive stream owned and drained throughout the test.
        let observer_diagnostics = diagnostics.clone();
        let (occupied_sender, occupied_receiver) = oneshot::channel();
        let (returned_sender, returned_receiver) = tokio::sync::watch::channel(None::<[f32; 3]>);
        let observer_teleport_ack = format!("已传送至 {:.2} {:.2} {:.2}。",initial_spawn[0],initial_spawn[1],initial_spawn[2]);
        let observer = tokio::spawn(async move {
            let mut occupied_sender = Some(occupied_sender);
            let mut saw_destination = false;
            let mut saw_spawn = false;
            let mut saw_chat = false;
            let mut snapshots = 0;
            let mut distant_messages = 0;
            while let Ok(message) = read_message(&mut recv2).await {
                if matches!(&message, ServerMessage::DistantTile { .. }) { distant_messages += 1; }
                if let ServerMessage::World3d(frame) = message {
                    let s = frame.snapshot;
                    snapshots += 1;
                    // The observer remains in the spawn region through both teleports.
                    assert_eq!(zombies(&s.actors), observer_ids);
                    let before = (saw_destination,saw_spawn,saw_chat);
                    assert!(!s.log.iter().any(|e| e.text.contains("未知指令")
                        || e.text.contains("飞行已开启")
                        || (e.text.contains("已传送至") && e.text != observer_teleport_ack)
                        || e.text.contains("已返回出生点")), "Private command feedback leaked to another player");
                    // Only this observer's own teleport may appear in its private
                    // feedback. Commander command replies remain private.
                    if exa_simulation::distance(s.body.position,initial_spawn)<0.02
                        && s.log.iter().any(|e|e.text==observer_teleport_ack) {
                        if let Some(sender) = occupied_sender.take() { let _ = sender.send(s.body.position); }
                    }
                    let expected_return = *returned_receiver.borrow();
                    saw_spawn |= saw_destination && expected_return.is_some()
                        && s.actors.iter().any(|a| {
                            a.id == id && expected_return.is_some_and(|p| exa_simulation::distance(a.position,p)<0.02)
                        });
                    saw_destination |= s
                        .actors
                        .iter()
                        .any(|a| a.id == id && a.position[0] < -200.0);
                    saw_chat |= s.log.iter().any(|e| e.text.contains("public message"));
                    let actor = s.actors.iter().find(|a| a.id==id).map(|a| a.position);
                    observer_diagnostics.lock().unwrap().observer = format!("snapshots={snapshots} distant={distant_messages} commander={actor:?} own_pos={:?} expected_return={expected_return:?} initial_spawn={initial_spawn:?} destination={saw_destination} returned={saw_spawn} chat={saw_chat}",s.body.position);
                    if before!=(saw_destination,saw_spawn,saw_chat) {
                        eprintln!("COMMAND_OBSERVER {:.3}s {:?}",started.elapsed().as_secs_f64(),observer_diagnostics.lock().unwrap().observer);
                    }
                    if saw_spawn && saw_chat {
                        return;
                    }
                }
            }
            panic!("observer missed teleport, spawn return or public chat");
        });
        chat(&mut send, "/fly on".into()).await;
        let start = loop {
            let s = online_snapshot(&mut model, source, &mut recv, 0).await;
            diagnostics.lock().unwrap().commander = format!("flight_wait pos={:?} seq={} flying={} log={:?}",s.body.position,s.seq,s.flying,s.log);
            if s.flying {
                break s.body.position;
            }
        };
        stage!("flight acknowledged; sending ascent");
        write_message(
            &mut send,
            &ClientMessage::Input3d {generation:0,
                seq: 1,
                input: PlayerInput {
                    jump: true,
                    sprint: true,
                    ..Default::default()
                },
            },
        )
        .await
        .unwrap();
        let airborne = online_snapshot(&mut model, source, &mut recv, 1).await;
        assert!(airborne.body.position[1] > start[1] + 0.3);
        stage!("ascent acknowledged; waiting command cooldown");
        tokio::time::sleep(Duration::from_millis(600)).await;
        chat(&mut send, "/tp -200.5 110 300.5".into()).await;
        stage!("teleport sent; waiting destination nearby-known");
        loop {
            online_snapshot(&mut model, source, &mut recv, 1).await;
            diagnostics.lock().unwrap().commander = model_summary(&model);
            assert!(model.terrain.blocks.len() <= MAX_LOADED_SECTIONS);
            if model.body.position[0] < -200.0 && model.terrain.nearby_known(model.body.position) {
                break;
            }
        }
        assert_eq!(model.body.position, [-200.5, 110.0, 300.5]);
        assert!(zombies(&model.actors).is_empty());
        assert_eq!(model.actors.len(), 2, "both players stay visible");
        assert!(model.flying);
        // Make the alternative-spawn rule deterministic: the other player now
        // occupies the exact original spawn. /spawn must choose another safe
        // location instead of returning to a fixed coordinate or overlapping it.
        stage!("destination ready; observer occupies original spawn");
        write_message(&mut send2,&ClientMessage::Chat3d {
            text:format!("/tp {} {} {}",initial_spawn[0],initial_spawn[1],initial_spawn[2]),
        }).await.unwrap();
        let occupied_position = occupied_receiver.await.unwrap();
        assert!(exa_simulation::distance(occupied_position,initial_spawn)<0.02);
        stage!("destination ready; sending malformed command");
        chat(&mut send, "/unknown".into()).await;
        loop {
            let s = online_snapshot(&mut model, source, &mut recv, 1).await;
            diagnostics.lock().unwrap().commander = format!("unknown_wait pos={:?} seq={} log={:?}",s.body.position,s.seq,s.log);
            if s.log.iter().any(|e| e.text.contains("未知指令")) {
                break;
            }
        }
        stage!("private malformed feedback received; sending public chat and descent");
        chat(&mut send, "public message".into()).await;
        // Ordinary malformed commands must not disconnect the sending player.
        write_message(
            &mut send,
            &ClientMessage::Input3d {generation:0,
                seq: 2,
                input: PlayerInput {
                    descend: true,
                    ..Default::default()
                },
            },
        )
        .await
        .unwrap();
        assert!(online_snapshot(&mut model, source, &mut recv, 2).await.body.position[1] < 110.0);
        stage!("descent acknowledged; waiting spawn cooldown");
        tokio::time::sleep(Duration::from_millis(600)).await;
        chat(&mut send, "/spawn".into()).await;
        stage!("spawn sent; waiting private acknowledgement and safe return area");
        let mut returned_position = None;
        loop {
            online_snapshot(&mut model, source, &mut recv, 2).await;
            diagnostics.lock().unwrap().commander = model_summary(&model);
            assert!(model.terrain.blocks.len() <= MAX_LOADED_SECTIONS);
            if returned_position.is_none() && model.log.iter().any(|entry| entry.text.contains("已返回出生点")) {
                let position = model.body.position;
                assert_eq!(zombies(&model.actors), initial_ids);
                assert!(exa_simulation::distance(position,initial_spawn)<=32.0,"spawn returns to the initial spawn region");
                assert!(exa_simulation::distance(position,occupied_position)>0.5,"occupied original spawn must not be reused");
                let acknowledgement = format!("已返回出生点 {:.2} {:.2} {:.2}。",position[0],position[1],position[2]);
                assert!(model.log.iter().any(|entry|entry.text==acknowledgement),"private acknowledgement describes the authoritative return position");
                returned_sender.send(Some(position)).unwrap();
                returned_position = Some(position);
                eprintln!("COMMAND_RETURN {:.3}s initial={initial_spawn:?} occupied={occupied_position:?} actual={position:?}",started.elapsed().as_secs_f64());
            }
            if let Some(position) = returned_position {
                if exa_simulation::distance(model.body.position,position)<0.02 && model.terrain.nearby_known(position) {
                    assert!(!exa_simulation::overlaps_grid(position,&model.terrain),"returned position is free of terrain");
                    break;
                }
            }
        }
        assert!(model.flying);
        stage!("spawn ready; waiting observer destination-return-chat evidence");
        observer.await.unwrap();
        stage!("observer passed; shutting down");
        c1.close(0u32.into(), b"done");
        c2.close(0u32.into(), b"done");
        server.shutdown().await;
    })
    .await
    .unwrap_or_else(|error| {
        let last = diagnostics.lock().unwrap();
        panic!("player commands timed out: {error}; elapsed={:?}; stage={}; commander={}; observer={}",started.elapsed(),last.stage,last.commander,last.observer);
    });
}

async fn online_snapshot(
    model: &mut exa_client_state::voxel::Client3d,
    source: online::Connection,
    recv: &mut quinn::RecvStream,
    seq: u32,
) -> Snapshot3d {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let message = read_message(recv).await.unwrap();
            let snapshot = match &message {
                ServerMessage::World3d(frame) => Some(frame.snapshot.clone()),
                _ => None,
            };
            online::receive(model, source, message);
            if let Some(snapshot) = snapshot {
                if snapshot.seq >= seq {
                    return snapshot;
                }
            }
        }
    })
    .await
    .expect("validated 3D frame timed out")
}

#[tokio::test]
async fn block_edits_reach_both_clients_and_consume_the_selected_stack() {
    let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
    let (address, cert, server) = loopback::Server::start(manager.clone());
    let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
    let (mut s1, mut r1) = c1.open_bi().await.unwrap();
    login(&mut s1, &mut r1, "Builder").await;
    let initial = snapshot(&mut r1, 0).await;
    let (_e2, c2) = connect_endpoint(address, cert).await.unwrap();
    let (mut s2, mut r2) = c2.open_bi().await.unwrap();
    login(&mut s2, &mut r2, "Observer").await;
    snapshot(&mut r2, 0).await;
    let feet = initial.body.position;
    // Mine beside the player, keeping the authoritative eye stationary.
    let target = [
        feet[0].floor() as i32 + 1,
        feet[1].round() as i32 - 1,
        feet[2].floor() as i32,
    ];
    let initial_offset: [f32; 3] = std::array::from_fn(|i| {
        target[i] as f32 + 0.5
            - feet[i]
            - if i == 1 {
                exa_simulation::EYE_HEIGHT
            } else {
                0.0
            }
    });
    let initial_yaw = initial_offset[0].atan2(-initial_offset[2]);
    let initial_pitch = initial_offset[1].atan2(initial_offset[0].hypot(initial_offset[2]));
    let expected = manager.lock().await.terrain.get(target);
    write_message(
        &mut s1,
        &ClientMessage::EditBlock(
            0,
            BlockEdit {
                target,
                expected,
                yaw: initial_yaw,
                pitch: initial_pitch,
                place: false,
                slot: 0,
                inventory_revision: initial.inventory.revision,
            },
        ),
    )
    .await
    .unwrap();
    async fn changed(recv: &mut quinn::RecvStream, cell: [i32; 3], block: u8) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let message = read_message(recv).await.unwrap();
                if let ServerMessage::World3d(frame) = &message {
                    let s = &frame.snapshot;
                    assert!(
                        s.container_error.is_empty(),
                        "edit rejected for {cell:?}: {}",
                        s.container_error
                    );
                }
                if let ServerMessage::Chunk3d { origin, blocks } = message {
                    let mut map = exa_simulation::grid::Grid::unknown();
                    if map.apply_chunk(origin, &blocks) && map.get(cell) == block {
                        break;
                    }
                }
            }
        })
        .await
        .expect("terrain edit did not reach peer");
    }
    changed(&mut r1, target, AIR).await;
    changed(&mut r2, target, AIR).await;
    let mined = snapshot(&mut r1, 0).await;
    assert_eq!(
        mined.inventory.slots[0].as_ref().unwrap().item_id,
        exa_server::items::registry()
            .unwrap()
            .block_item_id(expected)
            .unwrap()
    );
    assert_eq!(mined.inventory.slots[0].as_ref().unwrap().quantity, 1);
    tokio::time::sleep(Duration::from_millis(240)).await;
    let current = snapshot(&mut r1, 0).await;
    let anchor = [target[0], target[1] - 1, target[2]];
    let eye = [
        current.body.position[0],
        current.body.position[1] + exa_simulation::EYE_HEIGHT,
        current.body.position[2],
    ];
    let offset: [f32; 3] = std::array::from_fn(|i| anchor[i] as f32 + 0.5 - eye[i]);
    let yaw = offset[0].atan2(-offset[2]);
    let pitch = offset[1].atan2(offset[0].hypot(offset[2]));
    let (hit, expected_anchor) = {
        let w = manager.lock().await;
        (
            exa_simulation::targeting::target_block(&w.terrain, current.body.position, yaw, pitch)
                .unwrap(),
            w.terrain.get(anchor),
        )
    };
    assert_eq!(hit.position, anchor);
    let placed = std::array::from_fn(|i| hit.position[i] + hit.normal[i]);
    write_message(
        &mut s1,
        &ClientMessage::EditBlock(
            0,
            BlockEdit {
                target: anchor,
                expected: expected_anchor,
                yaw,
                pitch,
                place: true,
                slot: 0,
                inventory_revision: current.inventory.revision,
            },
        ),
    )
    .await
    .unwrap();
    changed(&mut r1, placed, expected).await;
    changed(&mut r2, placed, expected).await;
    assert!(snapshot(&mut r1, 0).await.inventory.is_empty());
    assert_eq!(manager.lock().await.terrain.get(placed), expected);
    c1.close(0u32.into(), b"done");
    c2.close(0u32.into(), b"done");
    server.shutdown().await;
}

#[tokio::test]
async fn two_clients_receive_voxels_move_jump_chat_and_disconnect_over_verified_quic() {
    tokio::time::timeout(Duration::from_secs(20), async {
        let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
        let (address, cert, server) = loopback::Server::start(manager.clone());
        let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
        let (mut s1, mut r1) = c1.open_bi().await.unwrap();
        let id1 = login(&mut s1, &mut r1, "Alice").await;
        assert_eq!(
            read_message(&mut r1).await.unwrap(),
            ServerMessage::ClockSync {
                mode: GameMode::Sandbox,
                clock: WorldClock::default()
            }
        );
        let ServerMessage::ItemCatalog(catalog) = read_message(&mut r1).await.unwrap() else {
            panic!("missing item definitions before first snapshot");
        };
        assert!(
            catalog.display_name(PIPE_ITEM) == "管道",
            "Wrong pipe label"
        );
        assert!(
            &catalog == exa_server::items::registry().unwrap(),
            "Client catalog differs from the server registry"
        );
        assert!(catalog.display_name(PUMP_ITEM) == "泵", "Wrong pump label");
        assert!(
            catalog.display_name(WATER_PURIFIER_ITEM) == "净水器",
            "Wrong purifier label"
        );
        let mut map = exa_simulation::grid::Grid::unknown();
        let mut chunks = 0;
        let initial = loop {
            match read_message(&mut r1).await.unwrap() {
                ServerMessage::Chunk3d { origin, blocks } => {
                    assert!(map.apply_chunk(origin, &blocks));
                    chunks += 1;
                }
                ServerMessage::World3d(frame) if map.nearby_known(frame.snapshot.body.position) => {
                    break frame.snapshot
                }
                ServerMessage::RecipeCatalog(_) => panic!("sandbox received survival recipes"),
                _ => {}
            }
        };
        assert!(initial.survival.is_none());
        assert!((72..=MAX_LOADED_SECTIONS).contains(&chunks));
        assert!(map.nearby_known(initial.body.position));
        let mut support = initial.body.position.map(|v| v.floor() as i32);
        support[1] -= 1;
        assert!(map.solid(support));
        let (_e2, c2) = connect_endpoint(address, cert).await.unwrap();
        let (mut s2, mut r2) = c2.open_bi().await.unwrap();
        let id2 = login(&mut s2, &mut r2, "Bob").await;
        let ServerMessage::ClockSync { mode, clock } = read_message(&mut r2).await.unwrap() else {
            panic!("missing join clock");
        };
        assert_eq!(mode, GameMode::Sandbox);
        assert!(clock.elapsed_ticks() > 0 && clock <= manager.lock().await.clock());
        assert_eq!(
            read_message(&mut r2).await.unwrap(),
            ServerMessage::ItemCatalog(catalog)
        );
        let bob = snapshot(&mut r2, 0).await;
        assert!(bob.actors.iter().any(|a| a.id == id1));
        assert_ne!(id1, id2);
        sandbox_input(
            &mut s1,
            1,
            PlayerInput {
                forward: 1.0,
                jump: true,
                ..Default::default()
            },
        )
        .await;
        let moved = snapshot(&mut r1, 1).await;
        assert!(moved.body.position[2] < initial.body.position[2]);
        assert!(moved.body.position[1] > initial.body.position[1] + 0.1);
        assert!(moved.actors.iter().any(|a| a.id == id2));
        let observed = loop {
            let s = snapshot(&mut r2, 0).await;
            if s.actors
                .iter()
                .any(|a| a.id == id1 && a.position[1] > initial.body.position[1] + 0.1)
            {
                break s;
            }
        };
        assert_eq!(
            observed.seq, 0,
            "ack is per player, never the simulation tick"
        );
        chat(&mut s1, "hello in 3D".into()).await;
        loop {
            let s = snapshot(&mut r2, 0).await;
            if s.log.iter().any(|e| e.text.contains("hello in 3D")) {
                break;
            }
        }
        write_message(&mut s2, &ClientMessage::Logout)
            .await
            .unwrap();
        loop {
            let s = snapshot(&mut r1, 1).await;
            if !s.actors.iter().any(|a| a.id == id2) {
                break;
            }
        }
        write_message(&mut s1, &ClientMessage::Logout)
            .await
            .unwrap();
        server.shutdown().await;
    })
    .await
    .expect("3D integration test timed out");
}
