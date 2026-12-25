use exa_client::network_client::{
    connect_endpoint, read_message, write_message, NetworkEvent, QuicSession, Transport,
};
use exa_protocol::*;
use exa_server::{
    network::{make_server_endpoint, serve_endpoint},
    voxel::VoxelWorld,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::{oneshot, Mutex};

#[path = "support/online.rs"]
mod online;

#[path = "multiplayer/crafting.rs"]
mod crafting;
#[path = "multiplayer/utility.rs"]
mod utility;

#[tokio::test]
async fn client_frames_match_legacy_quic_peer() -> anyhow::Result<()> {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (server, cert) = make_server_endpoint("127.0.0.1:0".parse()?)?;
        let (client, peer) = tokio::join!(connect_endpoint(server.local_addr()?, cert), async {
            server.accept().await.unwrap().await
        });
        let (_endpoint, connection) = client?;
        let peer = peer?;
        let (mut send, mut recv) = connection.open_bi().await?;
        let oversized = ClientMessage::Chat3d {
            text: "x".repeat(1_048_576),
        };
        assert_eq!(
            write_message(&mut send, &oversized)
                .await
                .unwrap_err()
                .to_string(),
            "message too large"
        );
        let ping = ClientMessage::Ping { seq: 0x01020304 };
        write_message(&mut send, &ping).await?;
        send.finish()?;
        let (mut tx, mut rx) = peer.accept_bi().await?;
        let body = rmp_serde::to_vec(&ping)?;
        let prefix = u32::try_from(body.len())?.to_be_bytes();
        assert_eq!(
            rx.read_to_end(1024).await?,
            [prefix.as_slice(), &body].concat()
        );

        // No FIN or body follows until the size error has been delivered.
        tx.write_all(&1_048_577u32.to_be_bytes()).await?;
        assert_eq!(
            read_message(&mut recv).await.unwrap_err().to_string(),
            "frame too large: 1048577"
        );
        tx.write_all(&[0; 4]).await?;
        for seq in [1, 2] {
            let body = rmp_serde::to_vec(&ServerMessage::Pong { seq })?;
            tx.write_all(&u32::try_from(body.len())?.to_be_bytes())
                .await?;
            tx.write_all(&body).await?;
        }
        // Zero is a valid frame length. Only MessagePack rejects the empty message.
        let empty = read_message(&mut recv).await.unwrap_err();
        assert!(empty.is::<rmp_serde::decode::Error>());
        for expected in [1, 2] {
            assert!(matches!(read_message(&mut recv).await?,
                ServerMessage::Pong { seq } if seq == expected));
        }
        for (bytes, count) in [(&[0, 0, 0][..], 3), (&[0, 0, 0, 2, 42][..], 1)] {
            let mut stream = peer.open_uni().await?;
            stream.write_all(bytes).await?;
            stream.finish()?;
            let mut recv = connection.accept_uni().await?;
            let error = read_message(&mut recv).await.unwrap_err();
            assert!(matches!(error.downcast_ref::<quinn::ReadExactError>(),
                Some(quinn::ReadExactError::FinishedEarly(n)) if *n == count));
        }
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

fn generated_chest(world: &VoxelWorld) -> [i32; 3] {
    for (origin, blocks) in &world.terrain.blocks {
        if let Some(i) = blocks.iter().position(|b| *b == CHEST) {
            return [
                origin[0] + (i % 16) as i32,
                origin[1] + (i / 256) as i32,
                origin[2] + ((i / 16) % 16) as i32,
            ];
        }
    }
    panic!("generated world has no chest");
}

#[tokio::test]
async fn stalled_authority_bounds_client_inputs_and_resumes_without_disconnect() {
    tokio::time::timeout(Duration::from_secs(20), async {
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
            let _ = stopped.await;
        }));
        let (_endpoint, connection) = connect_endpoint(address, cert).await.unwrap();
        let source = online::Connection::new();
        let (mut send, mut recv) = connection.open_bi().await.unwrap();
        let welcome = login_welcome(&mut send, &mut recv, "Flow control").await;
        let mut model = exa_client_core::voxel::Client3d::default();
        online::receive(&mut model, source, welcome);
        while !model.ready {
            online::receive(&mut model, source, read_message(&mut recv).await.unwrap());
        }
        let mut last_sent = 0;
        for _ in 0..2 {
            // Hold the same lock as generation/checkpointing: no authority inputs
            // can execute while the client keeps sampling at its normal 30 Hz.
            let stalled = manager.lock().await;
            let start_seq = last_sent;
            for _ in 0..40 {
                let mut message = None;
                let result = model.input(PlayerInput::default(), |input| {
                    message = Some(input);
                    Ok(())
                });
                if let Some(message) = message {
                    result.unwrap();
                    let ClientMessage::Input3d { seq, .. } = message else {
                        panic!("expected input");
                    };
                    assert_eq!(seq, last_sent + 1);
                    last_sent = seq;
                    write_message(&mut send, &message).await.unwrap();
                } else {
                    assert!(result.is_err());
                }
                tokio::time::sleep(Duration::from_secs_f32(exa_simulation::DT)).await;
            }
            assert_eq!(last_sent - start_seq, MAX_PENDING_INPUTS as u32);
            assert_eq!(model.pending.len(), MAX_PENDING_INPUTS);
            drop(stalled);
            while !model.pending.is_empty() {
                online::receive(&mut model, source, read_message(&mut recv).await.unwrap());
            }
            assert_eq!(manager.lock().await.player_count(), 1);
        }
        // The session is still usable for non-movement messages after recovery.
        write_message(
            &mut send,
            &ClientMessage::Chat3d {
                text: "recovered".into(),
            },
        )
        .await
        .unwrap();
        loop {
            let s = snapshot(&mut recv, last_sent).await;
            if s.log.iter().any(|entry| entry.text.contains("recovered")) {
                break;
            }
        }
        connection.close(0u32.into(), b"done");
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    })
    .await
    .expect("stalled authority recovery timed out");
}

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
    fn model_summary(model: &exa_client_core::voxel::Client3d) -> String {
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
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, manager, async {
            let _ = stopped.await;
        }));
        let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
        let source = online::Connection::new();
        let (mut send, mut recv) = c1.open_bi().await.unwrap();
        let welcome = login_welcome(&mut send, &mut recv, "Commander").await;
        let id = welcome_player(&welcome);
        let mut model = exa_client_core::voxel::Client3d::default();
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
        write_message(
            &mut send,
            &ClientMessage::Chat3d {
                text: "/fly on".into(),
            },
        )
        .await
        .unwrap();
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
        write_message(
            &mut send,
            &ClientMessage::Chat3d {
                text: "/tp -200.5 110 300.5".into(),
            },
        )
        .await
        .unwrap();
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
        write_message(
            &mut send,
            &ClientMessage::Chat3d {
                text: "/unknown".into(),
            },
        )
        .await
        .unwrap();
        loop {
            let s = online_snapshot(&mut model, source, &mut recv, 1).await;
            diagnostics.lock().unwrap().commander = format!("unknown_wait pos={:?} seq={} log={:?}",s.body.position,s.seq,s.log);
            if s.log.iter().any(|e| e.text.contains("未知指令")) {
                break;
            }
        }
        stage!("private malformed feedback received; sending public chat and descent");
        write_message(
            &mut send,
            &ClientMessage::Chat3d {
                text: "public message".into(),
            },
        )
        .await
        .unwrap();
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
        write_message(
            &mut send,
            &ClientMessage::Chat3d {
                text: "/spawn".into(),
            },
        )
        .await
        .unwrap();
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
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    })
    .await
    .unwrap_or_else(|error| {
        let last = diagnostics.lock().unwrap();
        panic!("player commands timed out: {error}; elapsed={:?}; stage={}; commander={}; observer={}",started.elapsed(),last.stage,last.commander,last.observer);
    });
}

#[tokio::test]
async fn exploration_streams_generated_columns_unloads_and_reconnects_at_negative_position() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/streaming-quic");
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join(format!("{}.bin", uuid::Uuid::new_v4()));
    run_negative_streaming_fixture(&path, None).await;
    println!("STREAMING_TEST_SAVE={}", path.display());
}

#[tokio::test]
#[ignore = "Prepare a fresh EXA_TERRAIN_RUN negative runway checkpoint over QUIC"]
async fn prepare_negative_streaming() {
    let raw = std::env::var("EXA_TERRAIN_RUN").expect("EXA_TERRAIN_RUN is required");
    let id: i64 = raw.parse().expect("EXA_TERRAIN_RUN must be an integer");
    assert!(id > 0 && raw == id.to_string());
    let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    assert!(std::fs::symlink_metadata(&target).unwrap().is_dir());
    let dir = target.join(format!("r10-terrain-{id}"));
    std::fs::create_dir(&dir).unwrap();
    let source_dir = dir.join("source");
    std::fs::create_dir(&source_dir).unwrap();
    let live = dir.join("world.bin");
    let source = source_dir.join("world.bin");
    run_negative_streaming_fixture(&live, Some(&source)).await;
    let uuid = uuid::Uuid::from_bytes([91; 16]);
    std::fs::write(dir.join("client.uuid"), format!("{uuid}\n")).unwrap();
    eprintln!(
        "Prepared negative streaming checkpoint at {} with identity {uuid}",
        live.display()
    );
}

async fn run_negative_streaming_fixture(
    path: &std::path::Path,
    baseline: Option<&std::path::Path>,
) {
    tokio::time::timeout(Duration::from_secs(40), async {
        let mut world = VoxelWorld::new(12345).unwrap();
        let chest = generated_chest(&world);
        // An isolated flat runway removes randomized trees/combat from this movement test.
        for x in (-64..112).step_by(16) {
            for z in (16..48).step_by(16) {
                for y in (0..WORLD_HEIGHT).step_by(16) {
                    let mut blocks = vec![AIR; 4096];
                    if y == 0 {
                        for by in 0..=6 {
                            for bz in 0..16 {
                                for bx in 0..16 {
                                    blocks[bx + 16 * (bz + 16 * by)] = STONE;
                                }
                            }
                        }
                    }
                    world.terrain.apply_chunk([x, y, z], &blocks);
                }
            }
        }
        // Preserve the existing chest block/container pair outside the runway lane.
        world.terrain.set(chest, CHEST);
        let initial_columns = world.terrain.columns().len();
        let manager = Arc::new(Mutex::new(world));
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let server_manager = manager.clone();
        let server = tokio::spawn(serve_endpoint(endpoint, server_manager, async {
            let _ = stopped.await;
        }));
        // Accelerate wall time only; every authority step still uses the shared 1/30 dt.
        let tick_manager = manager.clone();
        let ticker = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(2)).await;
                tick_manager.lock().await.tick();
            }
        });
        let uuid = [91; 16];
        let (_e, c) = connect_endpoint(address, cert.clone()).await.unwrap();
        let source = online::Connection::new();
        let (mut send, mut recv) = c.open_bi().await.unwrap();
        let welcome = login_welcome_uuid(&mut send, &mut recv, "Explorer", uuid).await;
        let id = welcome_player(&welcome);
        let mut model = exa_client_core::voxel::Client3d::default();
        online::receive(&mut model, source, welcome);
        let mut unloaded = 0;
        let mut seq = 0;
        let mut east = false;
        let final_body = loop {
            let message = read_message(&mut recv).await.unwrap();
            let snapshot = if let ServerMessage::World3d(frame) = &message {
                Some(frame.snapshot.clone())
            } else {
                None
            };
            if matches!(message, ServerMessage::UnloadColumn { .. }) {
                unloaded += 1;
            }
            online::receive(&mut model, source, message);
            assert!(model.terrain.columns().len() <= 49);
            if let Some(s) = snapshot {
                if !model.ready || s.seq < seq {
                    continue;
                }
                if s.body.position[0] > 80.0 {
                    east = true;
                }
                if east && s.body.position[0] < -35.0 {
                    break s.body;
                }
                seq += 1;
                write_message(
                    &mut send,
                    &ClientMessage::Input3d {
                        generation: 0,
                        seq,
                        input: PlayerInput {
                            strafe: if east { -1.0 } else { 1.0 },
                            ..Default::default()
                        },
                    },
                )
                .await
                .unwrap();
            }
        };
        assert!(unloaded > 0);
        assert!(manager.lock().await.terrain.columns().len() > initial_columns);
        assert!(model.terrain.has_column([-3, 2]));
        assert!(!model.terrain.has_column([5, 2]));
        c.close(0u32.into(), b"reconnect");
        while manager.lock().await.player_count() != 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        ticker.abort();
        let _ = ticker.await;
        if let Some(source_path) = baseline {
            manager.lock().await.save(source_path).unwrap();
        }
        manager.lock().await.save(path).unwrap();
        *manager.lock().await = VoxelWorld::load(path).unwrap();
        let (_e2, c2) = connect_endpoint(address, cert).await.unwrap();
        let source2 = online::Connection::new();
        let (mut send2, mut recv2) = c2.open_bi().await.unwrap();
        let welcome2 = login_welcome_uuid(&mut send2, &mut recv2, "Explorer renamed", uuid).await;
        let id2 = welcome_player(&welcome2);
        assert_eq!(id2, id);
        model = exa_client_core::voxel::Client3d::default();
        online::receive(&mut model, source2, welcome2);
        while !model.ready {
            online::receive(&mut model, source2, read_message(&mut recv2).await.unwrap());
        }
        assert!((model.body.position[0] - final_body.position[0]).abs() < 0.1);
        assert!(model.terrain.has_column([-3, 2]));
        c2.close(0u32.into(), b"done");
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    })
    .await
    .expect("streaming QUIC exploration timed out");
}

async fn snapshot(recv: &mut quinn::RecvStream, seq: u32) -> Snapshot3d {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let ServerMessage::World3d(frame) = read_message(recv).await.unwrap() {
                if frame.snapshot.seq >= seq {
                    return frame.snapshot;
                }
            }
        }
    })
    .await
    .expect("3D snapshot timed out")
}
async fn online_snapshot(
    model: &mut exa_client_core::voxel::Client3d,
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
async fn login(send: &mut quinn::SendStream, recv: &mut quinn::RecvStream, name: &str) -> u32 {
    login_uuid(send, recv, name, *uuid::Uuid::new_v4().as_bytes()).await
}
async fn login_uuid(
    send: &mut quinn::SendStream,
    recv: &mut quinn::RecvStream,
    name: &str,
    player_uuid: [u8; 16],
) -> u32 {
    welcome_player(&login_welcome_uuid(send, recv, name, player_uuid).await)
}
async fn login_welcome(
    send: &mut quinn::SendStream,
    recv: &mut quinn::RecvStream,
    name: &str,
) -> ServerMessage {
    login_welcome_uuid(send, recv, name, *uuid::Uuid::new_v4().as_bytes()).await
}
async fn login_welcome_uuid(
    send: &mut quinn::SendStream,
    recv: &mut quinn::RecvStream,
    name: &str,
    player_uuid: [u8; 16],
) -> ServerMessage {
    write_message(
        send,
        &ClientMessage::Login {
            version: PROTOCOL_VERSION,
            player_name: name.into(),
            player_uuid,
        },
    )
    .await
    .unwrap();
    match read_message(recv).await.unwrap() {
        welcome @ ServerMessage::Welcome3d { .. } => welcome,
        other => panic!("expected 3D welcome, got {other:?}"),
    }
}
fn welcome_player(message: &ServerMessage) -> u32 {
    match message {
        ServerMessage::Welcome3d { player_id, .. } => *player_id,
        other => panic!("expected 3D welcome, got {other:?}"),
    }
}

#[tokio::test]
async fn block_edits_reach_both_clients_and_consume_the_selected_stack() {
    let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
    let address = endpoint.local_addr().unwrap();
    let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
        let _ = stopped.await;
    }));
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
    stop.send(()).unwrap();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn stable_uuid_reconnects_after_rename_and_rejects_duplicate_online_identity() {
    let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
    let address = endpoint.local_addr().unwrap();
    let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
        let _ = stopped.await;
    }));
    let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
    let (mut s1, mut r1) = c1.open_bi().await.unwrap();
    let first = login_uuid(&mut s1, &mut r1, "Original", [5; 16]).await;
    snapshot(&mut r1, 0).await;
    write_message(
        &mut s1,
        &ClientMessage::Inventory(0, InventoryCommand::Select { slot: 7 }),
    )
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        while snapshot(&mut r1, 0).await.inventory.selected != 7 {}
    })
    .await
    .unwrap();
    let (_e2, c2) = connect_endpoint(address, cert.clone()).await.unwrap();
    let (mut s2, mut r2) = c2.open_bi().await.unwrap();
    write_message(
        &mut s2,
        &ClientMessage::Login {
            version: PROTOCOL_VERSION,
            player_name: "Duplicate".into(),
            player_uuid: [5; 16],
        },
    )
    .await
    .unwrap();
    assert!(
        matches!(
            tokio::time::timeout(Duration::from_secs(3), read_message(&mut r2))
                .await
                .unwrap()
                .unwrap(),
            ServerMessage::Error { code: 409, text }
                if text == "该玩家 UUID 已在线，请关闭另一个客户端或使用不同身份文件。"
        ),
        "Duplicate login must preserve the localized rejection"
    );
    assert_eq!(manager.lock().await.player_count(), 1);
    c1.close(0u32.into(), b"reconnect");
    tokio::time::timeout(Duration::from_secs(3), async {
        while manager.lock().await.player_count() != 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let (_e3, c3) = connect_endpoint(address, cert.clone()).await.unwrap();
    let (mut s3, mut r3) = c3.open_bi().await.unwrap();
    let second = login_uuid(&mut s3, &mut r3, "Renamed", [5; 16]).await;
    assert_ne!(
        first, second,
        "connection IDs remain separate from persistent UUID"
    );
    assert_eq!(snapshot(&mut r3, 0).await.inventory.selected, 7);
    let (_e4, c4) = connect_endpoint(address, cert).await.unwrap();
    let (mut s4, mut r4) = c4.open_bi().await.unwrap();
    login_uuid(&mut s4, &mut r4, "Renamed", [6; 16]).await;
    assert_eq!(
        snapshot(&mut r4, 0).await.inventory.selected,
        0,
        "same nickname with different UUID is a different player"
    );
    let _ = stop.send(());
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn survival_needs_are_private_ordered_and_bound_to_quic_connection() {
    tokio::time::timeout(Duration::from_secs(25), async {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/needs-quic")
            .join(format!("{}.bin", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let manager = Arc::new(Mutex::new(
            VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap(),
        ));
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
            let _ = stopped.await;
        }));
        let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
        let (_e2, c2) = connect_endpoint(address, cert.clone()).await.unwrap();
        let (mut s1, mut r1) = c1.open_bi().await.unwrap();
        let (mut s2, mut r2) = c2.open_bi().await.unwrap();
        let alice = login_uuid(&mut s1, &mut r1, "Alice", [1; 16]).await;
        let bob = login_uuid(&mut s2, &mut r2, "Bob", [2; 16]).await;
        let claim = |player_id| {
            ClientMessage::Needs(NeedsRequest {
                player_id,
                generation: 1,
                request_id: 1,
                revision: 0,
                action: NeedsAction::Claim,
            })
        };
        write_message(
            &mut s1,
            &ClientMessage::Inventory(2, InventoryCommand::Select { slot: 7 }),
        )
        .await
        .unwrap();
        write_message(&mut s2, &claim(alice)).await.unwrap();
        let a = claim(alice);
        let b = claim(bob);
        let (one, two) = tokio::join!(write_message(&mut s1, &a), write_message(&mut s2, &b));
        one.unwrap();
        two.unwrap();
        write_message(&mut s1, &a).await.unwrap();
        for recv in [&mut r1, &mut r2] {
            loop {
                let state = snapshot(recv, 0).await;
                let n = &state.survival.unwrap().needs;
                if n.request_id == 1 && n.water < 10000 {
                    assert!(n.claim_in > 0);
                    assert_eq!(state.inventory.selected, 0);
                    assert_eq!(state.inventory.slots[2].as_ref().unwrap().quantity, 3);
                    break;
                }
            }
        }
        let drink = |request_id, revision| {
            ClientMessage::Needs(NeedsRequest {
                player_id: alice,
                generation: 1,
                request_id,
                revision,
                action: NeedsAction::Use {
                    slot: 2,
                    item_id: DRINK.into(),
                },
            })
        };
        for r in [drink(2, 1), drink(2, 2), drink(3, 1)] {
            write_message(&mut s1, &r).await.unwrap();
        }
        loop {
            let state = snapshot(&mut r1, 0).await;
            if state.survival.unwrap().needs.request_id == 3 {
                assert_eq!(state.seq, 0);
                assert_eq!(state.inventory.revision, 2);
                assert_eq!(state.inventory.slots[2].as_ref().unwrap().quantity, 2);
                break;
            }
        }
        assert_eq!(snapshot(&mut r2, 0).await.inventory.revision, 1);
        let rest = |player_id, request_id, action| {
            ClientMessage::Needs(NeedsRequest {
                player_id,
                generation: 1,
                request_id,
                revision: 2,
                action,
            })
        };
        let cancel = |action_id| NeedsAction::CancelRest { action_id };
        for message in [
            rest(alice, 4, NeedsAction::StartRest),
            rest(alice, 5, cancel(4)),
            rest(alice, 6, NeedsAction::StartRest),
            rest(alice, 5, cancel(6)),
            rest(alice, 7, cancel(4)),
        ] {
            write_message(&mut s1, &message).await.unwrap();
        }
        let resting = loop {
            let state = snapshot(&mut r1, 0).await;
            let n = state.survival.unwrap().needs;
            if n.request_id == 7 {
                assert_eq!(state.seq, 0);
                assert_eq!(n.rest.unwrap().action_id, 6);
                break n;
            }
        };
        let jump = |seq| ClientMessage::Input3d {
            generation: 1,
            seq,
            input: PlayerInput {
                jump: true,
                ..Default::default()
            },
        };
        write_message(&mut s2, &jump(1)).await.unwrap();
        let active = snapshot(&mut r2, 1).await.survival.unwrap().needs;
        assert!(active.rest.is_none() && active.fatigue >= 2);
        write_message(
            &mut s1,
            &ClientMessage::Chat3d {
                text: "Still here".into(),
            },
        )
        .await
        .unwrap();
        let before = loop {
            let n = snapshot(&mut r1, 0).await.survival.unwrap().needs;
            assert_eq!(n.rest.unwrap().action_id, 6);
            if n.water < resting.water {
                break n;
            }
        };
        c1.close(0u32.into(), b"reconnect");
        while manager.lock().await.player_count() != 1 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // Bob keeps the world active while Alice's body is frozen.
        write_message(&mut s2, &jump(2)).await.unwrap();
        loop {
            let n = snapshot(&mut r2, 2).await.survival.unwrap().needs;
            if n.water + 6 < active.water {
                break;
            }
        }
        let (_e3, c3) = connect_endpoint(address, cert).await.unwrap();
        let (mut s3, mut r3) = c3.open_bi().await.unwrap();
        let next = login_uuid(&mut s3, &mut r3, "Alice", [1; 16]).await;
        let resumed = snapshot(&mut r3, 0).await.survival.unwrap().needs;
        assert!(resumed.rest.is_none());
        assert_eq!(resumed.fatigue, 0);
        assert!(before.water.abs_diff(resumed.water) <= 2);
        write_message(&mut s3, &drink(9, 0)).await.unwrap();
        write_message(&mut s3, &rest(alice, 10, NeedsAction::StartRest))
            .await
            .unwrap();
        write_message(&mut s3, &claim(next)).await.unwrap();
        loop {
            let state = snapshot(&mut r3, 0).await;
            let n = state.survival.unwrap().needs;
            if n.request_id != 0 {
                assert_eq!(n.request_id, 1);
                assert!(n.rest.is_none());
                assert!(n.claim_in > 0);
                assert_eq!(state.inventory.slots[2].as_ref().unwrap().quantity, 2);
                assert_eq!(state.inventory.revision, 0);
                break;
            }
        }
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    })
    .await
    .expect("survival QUIC timeout");
}

#[tokio::test]
async fn survival_tools_keep_their_owner_independent_identity_over_quic() {
    tokio::time::timeout(Duration::from_secs(25), async {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/chest-quic")
            .join(format!("tools-{}.bin", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let world = VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap();
        let position = generated_chest(&world);
        let manager = Arc::new(Mutex::new(world));
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
            let _ = stopped.await;
        }));
        // Use the same reachable spawn in succession, without a sandbox teleport.
        let mut donated = None;
        for (revision, name) in [(0, "Alice"), (1, "Bob")] {
            let (_endpoint, connection) = connect_endpoint(address, cert.clone()).await.unwrap();
            let (mut send, mut recv) = connection.open_bi().await.unwrap();
            login(&mut send, &mut recv, name).await;
            let initial = snapshot(&mut recv, 0).await;
            let starter = initial.inventory.slots[0].clone().unwrap();
            assert_eq!(starter.item_id, CROWBAR);
            assert_eq!(starter.instance.unwrap().durability, 60);
            write_message(
                &mut send,
                &ClientMessage::Container(1, ContainerCommand::Open { position }),
            )
            .await
            .unwrap();
            loop {
                let state = snapshot(&mut recv, 0).await;
                assert!(
                    state.container_error.is_empty(),
                    "{}",
                    state.container_error
                );
                if let Some(c) = state.container {
                    assert_eq!(c.revision, revision);
                    if revision == 1 {
                        assert_eq!(c.items.first(), donated.as_ref());
                        assert_ne!(donated.as_ref(), Some(&starter));
                    }
                    break;
                }
            }
            write_message(
                &mut send,
                &ClientMessage::Container(
                    1,
                    ContainerCommand::Transfer {
                        position,
                        revision,
                        inventory_revision: initial.inventory.revision,
                        slot: 0,
                        target: None,
                        quantity: 1,
                        deposit: revision == 0,
                    },
                ),
            )
            .await
            .unwrap();
            loop {
                let state = snapshot(&mut recv, 0).await;
                assert!(
                    state.container_error.is_empty(),
                    "{}",
                    state.container_error
                );
                if state.inventory.revision == initial.inventory.revision + 1 {
                    if revision == 0 {
                        assert_eq!(state.inventory.len(), 3);
                        let medical = state.inventory.slots[8].as_ref().unwrap();
                        assert_eq!((medical.item_id.as_str(), medical.quantity), (BANDAGE, 2));
                        donated = Some(starter);
                    } else {
                        assert_eq!(state.inventory.slots[0], Some(starter));
                        assert_eq!(state.inventory.slots[3], donated);
                    }
                    break;
                }
            }
            connection.close(0u32.into(), b"done");
            while manager.lock().await.player_count() != 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    })
    .await
    .expect("survival transfer timed out");
}

#[tokio::test]
async fn shared_chest_transfers_over_quic_reject_stale_requests_and_survive_reopen() {
    tokio::time::timeout(Duration::from_secs(20), async {
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
        let position = generated_chest(&*manager.lock().await);
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
            let _ = stopped.await;
        }));
        let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
        let (mut s1, mut r1) = c1.open_bi().await.unwrap();
        login(&mut s1, &mut r1, "ChestAlice").await;
        snapshot(&mut r1, 0).await;
        // Supplies and the chest now follow natural safe ground.
        for seq in 1..=30 {
            write_message(
                &mut s1,
                &ClientMessage::Input3d {
                    generation: 0,
                    seq,
                    input: PlayerInput {
                        pickup: true,
                        ..Default::default()
                    },
                },
            )
            .await
            .unwrap();
            snapshot(&mut r1, seq).await;
        }
        let alice = snapshot(&mut r1, 30).await;
        assert_eq!(alice.inventory.len(), 1);
        write_message(
            &mut s1,
            &ClientMessage::Inventory(
                0,
                InventoryCommand::Move {
                    revision: 1,
                    from: 0,
                    to: 9,
                    quantity: 1,
                },
            ),
        )
        .await
        .unwrap();
        loop {
            let s = snapshot(&mut r1, 30).await;
            if s.inventory.revision == 2 {
                assert!(s.inventory.slots[0].is_none());
                assert!(s.inventory.slots[9].is_some());
                break;
            }
        }
        write_message(
            &mut s1,
            &ClientMessage::Inventory(
                0,
                InventoryCommand::Move {
                    revision: 1,
                    from: 9,
                    to: 2,
                    quantity: 1,
                },
            ),
        )
        .await
        .unwrap();
        loop {
            let s = snapshot(&mut r1, 30).await;
            if !s.container_error.is_empty() {
                assert!(s.inventory.slots[9].is_some());
                assert!(s.inventory.slots[2].is_none());
                break;
            }
        }
        write_message(
            &mut s1,
            &ClientMessage::Inventory(
                0,
                InventoryCommand::QuickMove {
                    revision: 2,
                    slot: 9,
                },
            ),
        )
        .await
        .unwrap();
        write_message(
            &mut s1,
            &ClientMessage::Inventory(0, InventoryCommand::Select { slot: 8 }),
        )
        .await
        .unwrap();
        loop {
            let s = snapshot(&mut r1, 30).await;
            if s.inventory.revision == 3 && s.inventory.selected == 8 {
                assert!(s.inventory.slots[9].is_none());
                assert!(s.inventory.slots[0].is_some());
                break;
            }
        }
        let (_e2, c2) = connect_endpoint(address, cert).await.unwrap();
        let (mut s2, mut r2) = c2.open_bi().await.unwrap();
        login(&mut s2, &mut r2, "ChestBob").await;
        snapshot(&mut r2, 0).await;
        // Joiners can spawn on a different river bank; choose a supported approach
        // with line of sight instead of assuming the old flat-room coordinates.
        let approach = {
            let w = manager.lock().await;
            let mut candidates = Vec::new();
            for y in position[1] - 1..=position[1] + 2 {
                for z in position[2] - 2..=position[2] + 2 {
                    for x in position[0] - 2..=position[0] + 2 {
                        let p = [x as f32 + 0.5, y as f32, z as f32 + 0.5];
                        if w.terrain.solid([x, y - 1, z])
                            && w.terrain.get([x, y - 1, z]) != WATER
                            && !exa_simulation::overlaps(p, &|v| w.terrain.solid(v))
                            && exa_simulation::distance(p, alice.body.position) > 1.5
                            && exa_simulation::container_reachable(&w.terrain, p, position)
                        {
                            candidates.push(p);
                        }
                    }
                }
            }
            *candidates
                .first()
                .expect("generated chest has a second safe approach")
        };
        write_message(
            &mut s2,
            &ClientMessage::Chat3d {
                text: format!("/tp {} {} {}", approach[0], approach[1], approach[2]),
            },
        )
        .await
        .unwrap();
        loop {
            let state = snapshot(&mut r2, 0).await;
            if exa_simulation::distance(state.body.position, approach) < 0.1 {
                break;
            }
        }
        for send in [&mut s1, &mut s2] {
            write_message(
                send,
                &ClientMessage::Container(0, ContainerCommand::Open { position }),
            )
            .await
            .unwrap();
        }
        for recv in [&mut r1, &mut r2] {
            loop {
                let state = snapshot(recv, 0).await;
                assert!(
                    state.container_error.is_empty(),
                    "chest open failed at {:?}: {}",
                    state.body.position,
                    state.container_error
                );
                if state.container.is_some() {
                    break;
                }
            }
        }
        let command = |revision, deposit| {
            ClientMessage::Container(
                0,
                ContainerCommand::Transfer {
                    position,
                    revision,
                    inventory_revision: if deposit && revision == 0 {
                        3
                    } else {
                        u64::from(deposit)
                    },
                    slot: 0,
                    target: None,
                    quantity: 1,
                    deposit,
                },
            )
        };
        write_message(&mut s1, &command(0, true)).await.unwrap();
        loop {
            let s = snapshot(&mut r2, 0).await;
            if s.container.as_ref().is_some_and(|c| c.revision == 1) {
                assert_eq!(s.container.unwrap().items[0].quantity, 1);
                break;
            }
        }
        // Two clients observed revision 1. Only the first withdrawal may commit.
        write_message(&mut s2, &command(1, false)).await.unwrap();
        loop {
            let s = snapshot(&mut r2, 0).await;
            if !s.inventory.is_empty() {
                assert_eq!(s.inventory.slots[0].as_ref().unwrap().quantity, 1);
                break;
            }
        }
        write_message(&mut s1, &command(1, false)).await.unwrap();
        loop {
            let s = snapshot(&mut r1, 0).await;
            if !s.container_error.is_empty() {
                assert!(s.inventory.is_empty());
                break;
            }
        }
        write_message(&mut s2, &command(2, true)).await.unwrap();
        loop {
            if snapshot(&mut r2, 0)
                .await
                .container
                .is_some_and(|c| c.revision == 3)
            {
                break;
            }
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/chest-quic");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("world-{}.bin", std::process::id()));
        manager.lock().await.save(&path).unwrap();
        c1.close(0u32.into(), b"test complete");
        c2.close(0u32.into(), b"test complete");
        let _ = stop.send(());
        server.await.unwrap().unwrap();
        let mut restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain.get(position), CHEST);
        let (tx, mut rx) = tokio::sync::mpsc::channel(64);
        restored.register_player(42, tx).unwrap();
        restored.container_command(42, ContainerCommand::Open { position });
        restored.tick();
        let mut loaded_contents = None;
        while let Ok(message) = rx.try_recv() {
            if let ServerMessage::World3d(frame) = message {
                loaded_contents = frame.snapshot.container;
            }
        }
        let loaded = loaded_contents.expect("saved chest is usable after restart");
        assert_eq!(
            loaded.items,
            alice.inventory.iter().cloned().collect::<Vec<_>>()
        );
        assert_eq!(loaded.revision, 3);
    })
    .await
    .expect("chest QUIC integration timed out");
}
#[tokio::test]
async fn village_pantry_has_one_winner_for_the_same_worn_tool_over_quic() {
    race_structure_stock(
        [945, 36, -1461],
        ["945.5 36 -1458.5", "946.5 36 -1459.5"],
        CROWBAR,
    )
    .await;
}

#[tokio::test]
async fn village_clinic_and_grocer_share_finite_stock_over_quic() {
    race_structure_stock(
        [926, 36, -1435],
        ["926.5 36 -1437.5", "927.5 36 -1437.5"],
        BANDAGE,
    )
    .await;
    race_structure_stock(
        [926, 36, -1457],
        ["926.5 36 -1458.5", "927.5 36 -1458.5"],
        RATION,
    )
    .await;
}

#[tokio::test]
async fn village_medical_cabinet_and_food_shelf_are_shared_over_quic() {
    race_structure_stock(
        [923, 36, -1435],
        ["925.5 36 -1435.5", "925.5 36 -1436.5"],
        BANDAGE,
    )
    .await;
    race_structure_stock(
        [923, 36, -1457],
        ["925.5 36 -1457.5", "925.5 36 -1458.5"],
        RATION,
    )
    .await;
}

#[tokio::test]
async fn town_warehouse_tool_and_crate_are_shared_over_quic() {
    race_structure_stock(
        [-256, 29, -77],
        ["-253.5 29 -76.5", "-254.5 29 -75.5"],
        CROWBAR,
    )
    .await;
    race_structure_stock(
        [-256, 29, -74],
        ["-253.5 29 -73.5", "-254.5 29 -74.5"],
        RATION,
    )
    .await;
}

async fn race_structure_stock(position: [i32; 3], destinations: [&str; 2], expected: &str) {
    tokio::time::timeout(Duration::from_secs(20), async {
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, manager, async {
            let _ = stopped.await;
        }));
        let mut peers = Vec::new();
        let mut initial = None;
        for (name, destination) in ["Alice", "Bob"].into_iter().zip(destinations) {
            let (endpoint, connection) = connect_endpoint(address, cert.clone()).await.unwrap();
            let (mut tx, mut rx) = connection.open_bi().await.unwrap();
            login(&mut tx, &mut rx, name).await;
            write_message(
                &mut tx,
                &ClientMessage::Chat3d {
                    text: format!("/tp {destination}"),
                },
            )
            .await
            .unwrap();
            loop {
                let state = snapshot(&mut rx, 0).await;
                if state.log.iter().any(|e| e.text.contains("已传送至")) {
                    break;
                }
            }
            write_message(
                &mut tx,
                &ClientMessage::Container(0, ContainerCommand::Open { position }),
            )
            .await
            .unwrap();
            loop {
                let state = snapshot(&mut rx, 0).await;
                assert!(
                    state.container_error.is_empty(),
                    "{}",
                    state.container_error
                );
                if let Some(view) = state.container {
                    assert_eq!(view.revision, 0);
                    assert_eq!(view.items[0].item_id, expected);
                    if expected == CROWBAR {
                        let wear = view.items[0].instance.unwrap().durability;
                        if position == [945, 36, -1461] {
                            assert_eq!(wear, 15)
                        } else {
                            assert!((12..=48).contains(&wear))
                        }
                    } else {
                        assert_eq!(view.items.len(), 1);
                    }
                    assert_eq!(initial.get_or_insert_with(|| view.clone()), &view);
                    break;
                }
            }
            peers.push((endpoint, connection, tx, rx));
        }
        let initial = initial.unwrap();
        let take = ClientMessage::Container(
            0,
            ContainerCommand::Transfer {
                position,
                revision: 0,
                inventory_revision: 0,
                slot: 0,
                target: None,
                quantity: initial.items[0].quantity,
                deposit: false,
            },
        );
        for (_, _, tx, _) in &mut peers {
            write_message(tx, &take).await.unwrap();
        }
        let mut won = 0;
        for (_, conn, _, rx) in &mut peers {
            loop {
                let state = snapshot(rx, 0).await;
                if state.inventory.is_empty() && state.container_error.is_empty() {
                    continue;
                }
                let view = state.container.unwrap();
                assert_eq!(view.revision, 1);
                assert_eq!(view.items, initial.items[1..]);
                if state.container_error.is_empty() {
                    assert_eq!(state.inventory.slots[0].as_ref(), Some(&initial.items[0]));
                    won += 1;
                } else {
                    assert!(state.inventory.is_empty());
                    assert!(
                        state.container_error.contains("变化"),
                        "Missing stale transfer warning"
                    );
                }
                break;
            }
            conn.close(0u32.into(), b"done");
        }
        assert_eq!(won, 1);
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    })
    .await
    .expect("structure loot race timed out");
}

#[tokio::test]
async fn two_clients_receive_voxels_move_jump_chat_and_disconnect_over_verified_quic() {
    tokio::time::timeout(Duration::from_secs(20), async {
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
            let _ = stopped.await;
        }));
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
        write_message(
            &mut s1,
            &ClientMessage::Input3d {
                generation: 0,
                seq: 1,
                input: PlayerInput {
                    forward: 1.0,
                    jump: true,
                    ..Default::default()
                },
            },
        )
        .await
        .unwrap();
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
        write_message(
            &mut s1,
            &ClientMessage::Chat3d {
                text: "hello in 3D".into(),
            },
        )
        .await
        .unwrap();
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
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    })
    .await
    .expect("3D integration test timed out");
}
#[tokio::test]
async fn quic_transport_delivers_3d_snapshots_and_closes_remote_session() {
    let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
    let address = endpoint.local_addr().unwrap();
    let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
        let _ = stopped.await;
    }));
    let identity = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/network-identities")
        .join(format!("{}.uuid", uuid::Uuid::new_v4()));
    let mut session =
        QuicSession::connect_identity(address, "adapter".into(), cert, identity).unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match session.poll() {
                Some(NetworkEvent::Message(ServerMessage::World3d(_))) => break,
                Some(NetworkEvent::Disconnected(reason)) => panic!("{reason}"),
                _ => tokio::time::sleep(Duration::from_millis(5)).await,
            }
        }
    })
    .await
    .unwrap();
    drop(session);
    tokio::time::timeout(Duration::from_secs(3), async {
        while manager.lock().await.player_count() != 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("remote session leaked");
    let _ = stop.send(());
    server.await.unwrap().unwrap();
}
#[tokio::test]
async fn utility_inventories_reach_both_clients_over_verified_quic() {
    tokio::time::timeout(Duration::from_secs(20), async {
        // Seed a read-only subscription fixture before recipes or utility controls exist.
        let mut world = VoxelWorld::new(12345).unwrap();
        let kinds = [
            EquipmentKind::Generator,
            EquipmentKind::Cable,
            EquipmentKind::WaterIntake,
            EquipmentKind::WaterPurifier,
        ];
        for (i, kind) in kinds.into_iter().enumerate() {
            let id = i as u64 + 1;
            let origin = [27 + i as i32, 120, 32];
            assert_eq!(world.terrain.get(origin), AIR);
            world.terrain.equipment.insert(
                id,
                Equipment {
                    id,
                    kind,
                    origin,
                    revision: 0,
                    axis: 0,
                    pipe_ends: None,
                    tank_size: None,
                    column_design: None,
                    contents: vec![],
                    internal_energy_j: 0.0,
                    enabled: false,
                    unit_enabled: false,
                    opening: 1.0,
                    pump_reversed: false,
                    thermal: None,
                    reading: None,
                    utility: match kind {
                        EquipmentKind::Generator => Some(UtilityInventory::Fuel(3_000_000_000)),
                        EquipmentKind::WaterPurifier => Some(UtilityInventory::DrinkingWater(17)),
                        _ => None,
                    },
                },
            );
        }
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(
            endpoint,
            Arc::new(Mutex::new(world)),
            async {
                let _ = stopped.await;
            },
        ));
        let mut peers = vec![];
        for name in ["builder", "observer"] {
            let (client, connection) = connect_endpoint(address, cert.clone()).await.unwrap();
            let source = online::Connection::new();
            let (mut tx, mut rx) = connection.open_bi().await.unwrap();
            let welcome = login_welcome(&mut tx, &mut rx, name).await;
            let mut model = exa_client_core::voxel::Client3d::default();
            online::receive(&mut model, source, welcome);
            while !model.ready || model.terrain.equipment.len() < kinds.len() {
                online::receive(&mut model, source, read_message(&mut rx).await.unwrap());
            }
            let devices = &model.terrain.equipment;
            assert_eq!(devices.values().map(|d| d.kind).collect::<Vec<_>>(), kinds);
            assert_eq!(
                devices[&1].utility,
                Some(UtilityInventory::Fuel(3_000_000_000))
            );
            assert_eq!(
                devices[&4].utility,
                Some(UtilityInventory::DrinkingWater(17))
            );
            assert!(devices[&2].is_empty() && devices[&3].is_empty());
            assert!(!devices[&1].is_empty() && !devices[&4].is_empty());
            peers.push((client, connection, tx, rx));
        }
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    })
    .await
    .expect("utility subscription timed out");
}

#[tokio::test]
async fn old_protocol_cannot_join_the_3d_world() {
    assert_eq!(PROTOCOL_VERSION, 37);
    let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
    let address = endpoint.local_addr().unwrap();
    let manager = Arc::new(Mutex::new(VoxelWorld::new(1).unwrap()));
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
        let _ = stopped.await;
    }));
    for (identity, version) in [(1, 35), (2, 36), (3, 38)] {
        let (_endpoint, connection) = connect_endpoint(address, cert.clone()).await.unwrap();
        let (mut send, mut recv) = connection.open_bi().await.unwrap();
        write_message(
            &mut send,
            &ClientMessage::Login {
                version,
                player_name: format!("unsupported-{version}"),
                player_uuid: [identity; 16],
            },
        )
        .await
        .unwrap();
        assert!(
            tokio::time::timeout(Duration::from_secs(3), read_message(&mut recv))
                .await
                .unwrap()
                .is_err(),
            "protocol {version} must be rejected"
        );
        assert_eq!(manager.lock().await.player_count(), 0);
    }
    let (_endpoint, connection) = connect_endpoint(address, cert).await.unwrap();
    let (mut send, mut recv) = connection.open_bi().await.unwrap();
    write_message(
        &mut send,
        &ClientMessage::Login {
            version: 37,
            player_name: "v37 accepted".into(),
            player_uuid: [37; 16],
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(3), read_message(&mut recv))
            .await
            .unwrap()
            .unwrap(),
        ServerMessage::Welcome3d { .. }
    ));
    assert_eq!(manager.lock().await.player_count(), 1);
    connection.close(0u32.into(), b"v37 disconnect");
    tokio::time::timeout(Duration::from_secs(3), async {
        while manager.lock().await.player_count() != 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("v37 disconnect did not release the player");
    let _ = stop.send(());
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn wrong_certificate_is_rejected_and_missing_file_surfaces_asynchronously() {
    let (endpoint, _) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
    let address = endpoint.local_addr().unwrap();
    let (_other, wrong_cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
    let manager = Arc::new(Mutex::new(VoxelWorld::new(1).unwrap()));
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
        let _ = stopped.await;
    }));
    assert!(connect_endpoint(address, wrong_cert).await.is_err());
    assert_eq!(manager.lock().await.player_count(), 0);
    let mut transport = QuicSession::connect_file_identity(
        address,
        "missing".into(),
        format!("target/nonexistent-certificate-{}.der", std::process::id()),
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/network-identities")
            .join(format!("{}.uuid", uuid::Uuid::new_v4())),
    )
    .unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(NetworkEvent::Disconnected(reason)) = transport.poll() {
                assert!(reason.contains("read server certificate"));
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    drop(transport);
    let _ = stop.send(());
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn shared_shelter_loses_a_wall_for_both_survivors_over_quic() {
    async fn observe(recv: &mut quinn::RecvStream, shelter: Shelter) -> ThermalView {
        loop {
            let state = snapshot(recv, 0).await;
            assert!(
                state.container_error.is_empty(),
                "{}",
                state.container_error
            );
            let view = state.survival.unwrap().needs.thermal;
            if view.shelter == shelter {
                return view;
            }
        }
    }
    tokio::time::timeout(Duration::from_secs(30), async {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/thermal-quic")
            .join(format!("{}.bin", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut world = VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap();
        // Reopen the fixture to index a flat snowy platform for two diagonal spawns.
        for x in 23..=33 {
            for z in 27..=37 {
                world.terrain.set([x, 110, z], SNOW);
            }
        }
        // A physics step between logins can raise Alice slightly, so a cardinal
        // neighbor can be more than one metre away in 3D. Ice keeps the same
        // cold surface height but excludes those four cells from spawn sites.
        for [x, z] in [[28, 31], [27, 32], [29, 32], [28, 33]] {
            world.terrain.set([x, 110, z], ICE);
        }
        world.save(&path).unwrap();
        let manager = Arc::new(Mutex::new(
            VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap(),
        ));
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
            let _ = stopped.await;
        }));
        let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
        let (_e2, c2) = connect_endpoint(address, cert).await.unwrap();
        let (mut s1, mut r1) = c1.open_bi().await.unwrap();
        let (mut s2, mut r2) = c2.open_bi().await.unwrap();
        let a = login(&mut s1, &mut r1, "Alice").await;
        login(&mut s2, &mut r2, "Bob").await;
        let first = snapshot(&mut r1, 0).await;
        let other = snapshot(&mut r2, 0).await;
        let [x, y, z] = first.body.position.map(|v| v.floor() as i32);
        let [u, h, v] = other.body.position.map(|v| v.floor() as i32);
        assert_eq!((y, h, (x - u).abs(), (z - v).abs()), (111, 111, 1, 1));
        let (one, two) = tokio::join!(
            observe(&mut r1, Shelter::Open),
            observe(&mut r2, Shelter::Open)
        );
        assert_eq!(one, two);
        assert!(one.high && one.snow && one.change == -3);
        // Two perpendicular sight lines intersect at the same head-height plank.
        let target = [x, y + 1, v];
        {
            let mut w = manager.lock().await;
            for cell in [
                [x, y + 3, z],
                [u, y + 3, v],
                [x - 2, y + 1, z],
                [x + 2, y + 1, z],
                [u, y + 1, v - 2],
                [u, y + 1, v + 2],
                target,
            ] {
                w.terrain.set(cell, PLANK);
            }
        }
        let (one, two) = tokio::join!(
            observe(&mut r1, Shelter::Enclosed),
            observe(&mut r2, Shelter::Enclosed)
        );
        assert_eq!((one.change, two.change), (2, 2));
        write_message(
            &mut s1,
            &ClientMessage::EditBlock(
                a,
                BlockEdit {
                    target,
                    expected: PLANK,
                    yaw: if v < z { 0. } else { std::f32::consts::PI },
                    pitch: 0.,
                    place: false,
                    slot: 0,
                    inventory_revision: first.inventory.revision,
                },
            ),
        )
        .await
        .unwrap();
        let (one, two) = tokio::join!(
            observe(&mut r1, Shelter::Covered),
            observe(&mut r2, Shelter::Covered)
        );
        assert_eq!((one.change, two.change), (-1, -1));
        assert_eq!(manager.lock().await.terrain.get(target), AIR);
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    })
    .await
    .expect("shared shelter QUIC timeout");
}

#[tokio::test]
async fn leg_wound_prediction_replay_and_dressing_across_quic_reconnect() {
    tokio::time::timeout(Duration::from_secs(40), async {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/injury-quic")
            .join(format!("{}.bin", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let manager = Arc::new(Mutex::new(
            VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap(),
        ));
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
            let _ = stopped.await;
        }));
        let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
        let (_e2, c2) = connect_endpoint(address, cert.clone()).await.unwrap();
        let source = online::Connection::new();
        let (mut s1, mut r1) = c1.open_bi().await.unwrap();
        let (mut s2, mut r2) = c2.open_bi().await.unwrap();
        let welcome = login_welcome_uuid(&mut s1, &mut r1, "Alice", [1; 16]).await;
        let alice = welcome_player(&welcome);
        login_uuid(&mut s2, &mut r2, "Bob", [2; 16]).await;
        // Continuously drain Bob's stream including cold-start terrain. A stalled
        // peer should be disconnected by the bounded server, not used as an observer.
        let observer = tokio::spawn(async move {
            let mut positions = Vec::new();
            loop {
                let s = snapshot(&mut r2, 0).await;
                let n = s.survival.unwrap().needs;
                assert_eq!(n.wounds, [Wound::default(); 6]);
                assert!(n.dressing.is_none());
                if let Some(a) = s.actors.iter().find(|a| a.id == alice) {
                    if a.hp == 96 {
                        positions.push(a.position);
                    }
                } else if !positions.is_empty() {
                    return positions;
                }
            }
        });
        let mut model = exa_client_core::voxel::Client3d::default();
        online::receive(&mut model, source, welcome);
        // Reach a real NPC on the default seed. No privileged wound injection.
        let mut seq = 0;
        loop {
            let msg = read_message(&mut r1).await.unwrap();
            let current = matches!(&msg,ServerMessage::World3d(frame) if frame.snapshot.seq==seq);
            online::receive(&mut model, source, msg);
            if !current || !model.ready {
                continue;
            }
            if model.hp < 100 {
                break;
            }
            assert!(seq < 350, "enemy unreachable at {:?}", model.body.position);
            let pos = model.body.position;
            let target = model
                .actors
                .iter()
                .filter(|a| a.kind == 1)
                .min_by(|a, b| {
                    exa_simulation::distance(pos, a.position)
                        .total_cmp(&exa_simulation::distance(pos, b.position))
                })
                .unwrap()
                .position;
            let yaw = (target[0] - pos[0]).atan2(pos[2] - target[2]);
            let mut packet = None;
            model
                .input(
                    PlayerInput {
                        forward: 1.,
                        yaw,
                        jump: true,
                        ..Default::default()
                    },
                    |msg| {
                        packet = Some(msg);
                        Ok(())
                    },
                )
                .unwrap();
            seq += 1;
            write_message(&mut s1, &packet.unwrap()).await.unwrap();
        }
        assert_eq!(model.hp, 96);
        assert_eq!(model.survival.as_ref().unwrap().needs.wounds[4].damage, 16);
        write_message(
            &mut s1,
            &ClientMessage::Chat3d {
                text: "/spawn".into(),
            },
        )
        .await
        .unwrap();
        loop {
            online::receive(&mut model, source, read_message(&mut r1).await.unwrap());
            if model.body.grounded
                && model.survival.as_ref().unwrap().needs.near_spawn
                && model.terrain.nearby_known(model.body.position)
            {
                break;
            }
        }
        let motion = PlayerInput {
            strafe: 1.,
            ..Default::default()
        };
        let stalled = manager.lock().await;
        for _ in 0..2 {
            let mut packet = None;
            model
                .input(motion, |msg| {
                    packet = Some(msg);
                    Ok(())
                })
                .unwrap();
            write_message(&mut s1, &packet.unwrap()).await.unwrap();
        }
        let predicted = model.body;
        assert!((predicted.velocity[0] - exa_simulation::SPEED * 0.96).abs() < 1e-5);
        drop(stalled);
        // The frame is consumed in order below so auxiliary and staged ground
        // messages cannot be skipped while waiting for the next ACK.
        while model.last_ack() < seq + 1 {
            online::receive(&mut model, source, read_message(&mut r1).await.unwrap());
        }
        assert_eq!(model.pending.len(), 1);
        assert_eq!(model.body, predicted);
        while model.last_ack() < seq + 2 {
            online::receive(&mut model, source, read_message(&mut r1).await.unwrap());
        }
        assert_eq!(model.body, predicted);
        assert!(model.pending.is_empty());
        let dress = |player_id, request_id| {
            ClientMessage::Needs(NeedsRequest {
                player_id,
                generation: 1,
                request_id,
                revision: 0,
                action: NeedsAction::Bandage {
                    part: BodyPart::LeftLeg,
                    slot: 8,
                    item_id: BANDAGE.into(),
                },
            })
        };
        write_message(&mut s1, &dress(alice, 1)).await.unwrap();
        loop {
            let n = snapshot(&mut r1, seq + 2).await.survival.unwrap().needs;
            if n.request_id == 1 {
                assert!(n.dressing.is_some(), "Dressing did not start");
                break;
            }
        }
        c1.close(0u32.into(), b"disconnect during treatment");
        while manager.lock().await.player_count() != 1 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(observer.await.unwrap().contains(&predicted.position));
        let (_e3, c3) = connect_endpoint(address, cert).await.unwrap();
        let (mut s3, mut r3) = c3.open_bi().await.unwrap();
        let next = login_uuid(&mut s3, &mut r3, "Alice", [1; 16]).await;
        let resumed = snapshot(&mut r3, 0).await;
        let n = resumed.survival.unwrap().needs;
        assert!(n.dressing.is_none() && n.wounds[4].bleeding == 1);
        assert_eq!(resumed.inventory.slots[8].as_ref().unwrap().quantity, 2);
        for packet in [dress(alice, 99), dress(next, 1), dress(next, 1)] {
            write_message(&mut s3, &packet).await.unwrap();
        }
        loop {
            let s = snapshot(&mut r3, 0).await;
            let n = s.survival.unwrap().needs;
            if n.request_id == 0 {
                continue;
            }
            assert_eq!(n.request_id, 1);
            if n.dressing.is_some() {
                continue;
            }
            assert!(n.wounds[4].bandaged, "Wound was not bandaged");
            assert_eq!(s.inventory.slots[8].as_ref().unwrap().quantity, 1);
            assert_eq!(s.inventory.revision, 1);
            break;
        }
        write_message(&mut s3, &dress(next, 1)).await.unwrap();
        write_message(&mut s3, &dress(next, 2)).await.unwrap();
        loop {
            let s = snapshot(&mut r3, 0).await;
            let n = s.survival.unwrap().needs;
            if n.request_id == 2 {
                assert!(n.dressing.is_none());
                assert_eq!(s.inventory.revision, 1);
                assert_eq!(s.inventory.slots[8].as_ref().unwrap().quantity, 1);
                break;
            }
        }
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    })
    .await
    .expect("injury QUIC timeout");
}

// Prepare only a fresh test checkpoint. Both clients subsequently use the
// normal TLS login, movement, death, transfer and succession paths.
fn rescue_fixture(path: &std::path::Path) {
    use exa_server::player_data::{self, ItemStack};
    let mut world = VoxelWorld::open_or_create(path, GameMode::Survival).unwrap();
    for x in 23..=33 {
        for z in 27..=37 {
            world.terrain.set([x, 110, z], SNOW);
        }
    }
    world.save(path).unwrap();
    let mut world = VoxelWorld::open_or_create(path, GameMode::Survival).unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
    world
        .register_profile(1, [1; 16], "Alice".into(), tx.clone())
        .unwrap();
    // Nearly severe hypothermia. Preserve the actual subsecond accumulator.
    for _ in 0..3780 {
        world.tick();
        while rx.try_recv().is_ok() {}
    }
    world
        .register_profile(2, [2; 16], "Bob".into(), tx)
        .unwrap();
    world.save(path).unwrap();
    let mut files = std::fs::read_dir(path.with_extension("players")).unwrap();
    let file = files.next().unwrap().unwrap().path();
    assert!(files.next().is_none());
    let mut players = player_data::read(&file).unwrap();
    for p in &mut players.players {
        if p.uuid == [1; 16] {
            p.health = 2.;
            continue;
        }
        // A single ration fits. All other items including both tools must survive.
        for slot in 1..INVENTORY_SLOTS as u8 {
            if let Some(stack) = p.inventory.iter_mut().find(|s| s.slot == slot) {
                stack.count = if slot == 1 { 63 } else { 64 };
            } else {
                p.inventory.push(ItemStack {
                    slot,
                    id: RATION.into(),
                    count: 64,
                });
            }
        }
    }
    let prepared = file.with_extension("fixture");
    player_data::write_new(&prepared, &players).unwrap();
    std::fs::rename(prepared, file).unwrap();
}

#[tokio::test]
async fn survival_partial_remains_succession_and_restart_over_quic() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/rescue-quic")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("world3d.bin");
    rescue_fixture(&path);
    if let Ok(key) = std::env::var("EXA_RESCUE_FIXTURE") {
        assert!(!key.is_empty() && key.bytes().all(|c| c.is_ascii_digit()));
        let dest = dir.parent().unwrap().join(key);
        std::fs::create_dir(&dest).unwrap();
        std::fs::copy(&path, dest.join("world3d.bin")).unwrap();
        for ext in ["players", "chunks", "industry", "entities"] {
            let copy = dest.join(format!("world3d.{ext}"));
            std::fs::create_dir(&copy).unwrap();
            for entry in std::fs::read_dir(path.with_extension(ext)).unwrap() {
                let file = entry.unwrap();
                std::fs::copy(file.path(), copy.join(file.file_name())).unwrap();
            }
        }
        for id in [1, 2] {
            std::fs::write(
                dest.join(format!("{id}.uuid")),
                uuid::Uuid::from_bytes([id; 16]).to_string(),
            )
            .unwrap();
        }
    }
    tokio::time::timeout(Duration::from_secs(45), async {
        let mut final_slots = None;
        for reopened in [false, true] {
            let world = VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap();
            let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
            let address = endpoint.local_addr().unwrap();
            let (stop, stopped) = oneshot::channel();
            let server = tokio::spawn(serve_endpoint(
                endpoint,
                Arc::new(Mutex::new(world)),
                async {
                    let _ = stopped.await;
                },
            ));
            let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
            let (_e2, c2) = connect_endpoint(address, cert).await.unwrap();
            let (mut s1, mut r1) = c1.open_bi().await.unwrap();
            let (mut s2, mut r2) = c2.open_bi().await.unwrap();
            login_uuid(&mut s2, &mut r2, "Bob", [2; 16]).await;
            let alice = login_uuid(&mut s1, &mut r1, "Alice", [1; 16]).await;
            let (first, second) = tokio::join!(snapshot(&mut r1, 0), snapshot(&mut r2, 0));
            if reopened {
                let owner = first.survival.unwrap();
                assert_eq!(owner.life.generation, 2);
                assert!(owner.death_cause.is_none() && owner.remains.is_empty());
                assert_eq!(owner.needs.wounds, [Wound::default(); 6]);
                assert_eq!(first.hp, 100);
                assert_eq!(
                    Some((first.inventory.slots, second.inventory.slots)),
                    final_slots
                );
            } else {
                assert_eq!(first.hp, 2);
                let tool = first.inventory.slots[0].clone().unwrap();
                let input = |generation, seq, pickup| ClientMessage::Input3d {
                    generation,
                    seq,
                    input: PlayerInput {
                        pickup,
                        ..Default::default()
                    },
                };
                let (dead, other) = tokio::join!(
                    async {
                        loop {
                            let a = snapshot(&mut r1, 0).await;
                            if a.hp == 0 {
                                break a;
                            }
                        }
                    },
                    async {
                        loop {
                            let b = snapshot(&mut r2, 0).await;
                            let report = b.survival.unwrap();
                            assert!(report.death_cause.is_none());
                            if !report.remains.is_empty() {
                                break report;
                            }
                        }
                    }
                );
                assert_eq!(
                    dead.survival.unwrap().death_cause,
                    Some(DeathCause::Hypothermia)
                );
                assert!(dead.inventory.is_empty());
                assert_eq!(other.remains.len(), 1);
                assert!(other.remains[0].reachable);
                write_message(&mut s2, &input(1, 1, true)).await.unwrap();
                let bob = snapshot(&mut r2, 1).await;
                assert_eq!(bob.inventory.slots[1].as_ref().unwrap().quantity, 64);
                assert_eq!(bob.inventory.slots[0], second.inventory.slots[0]);
                assert_eq!(bob.survival.unwrap().remains[0].stacks, 4);
                for msg in [
                    ClientMessage::NewCharacter { generation: 1 },
                    ClientMessage::NewCharacter { generation: 1 },
                    ClientMessage::Needs(NeedsRequest {
                        player_id: alice,
                        generation: 1,
                        request_id: 91,
                        revision: 0,
                        action: NeedsAction::Claim,
                    }),
                    ClientMessage::Inventory(
                        1,
                        InventoryCommand::Move {
                            revision: 0,
                            from: 0,
                            to: 10,
                            quantity: 1,
                        },
                    ),
                    input(1, 1, true),
                    input(2, 2, false),
                ] {
                    write_message(&mut s1, &msg).await.unwrap();
                }
                let next = snapshot(&mut r1, 2).await;
                let owner = next.survival.unwrap();
                assert_eq!(owner.life.generation, 2);
                assert!(owner.death_cause.is_none() && owner.remains[0].reachable);
                assert_eq!(owner.needs.request_id, 0);
                assert_eq!(next.inventory.revision, 0);
                assert_ne!(next.inventory.slots[0].as_ref().unwrap(), &tool);
                write_message(&mut s1, &input(2, 3, true)).await.unwrap();
                let collected = snapshot(&mut r1, 3).await;
                assert!(collected.survival.unwrap().remains.is_empty());
                assert_eq!(collected.inventory.slots[3], Some(tool));
                for (slot, total) in [(1, 3), (2, 4), (8, 4)] {
                    assert_eq!(
                        collected.inventory.slots[slot].as_ref().unwrap().quantity,
                        total
                    );
                }
                loop {
                    if snapshot(&mut r2, 1)
                        .await
                        .survival
                        .unwrap()
                        .remains
                        .is_empty()
                    {
                        break;
                    }
                }
                final_slots = Some((collected.inventory.slots, bob.inventory.slots));
            }
            stop.send(()).unwrap();
            server.await.unwrap().unwrap();
        }
    })
    .await
    .expect("survival death and restart timed out");
}

#[tokio::test]
async fn visible_pursuit_matches_on_both_quic_clients() {
    paired_pursuit(false).await;
}

#[tokio::test]
async fn audible_swing_beyond_sight_matches_on_both_quic_clients() {
    paired_pursuit(true).await;
}

async fn paired_pursuit(audible: bool) {
    async fn movement(recv: &mut quinn::RecvStream, start: &Actor3d) -> Vec<Actor3d> {
        let mut samples = Vec::new();
        while samples.len() < 6 {
            let s = snapshot(recv, 0).await;
            let zombie = s.actors.into_iter().find(|a| a.id == start.id).unwrap();
            let [x, _, z] = zombie.position;
            if (x - start.position[0]).hypot(z - start.position[2]) > 0.02 {
                samples.push(zombie);
            }
        }
        samples
    }

    tokio::time::timeout(Duration::from_secs(25), async {
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let manager = Arc::new(Mutex::new(VoxelWorld::new(200).unwrap()));
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
            let _ = stopped.await;
        }));
        let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
        let (_e2, c2) = connect_endpoint(address, cert).await.unwrap();
        let (mut s1, mut r1) = c1.open_bi().await.unwrap();
        let (mut s2, mut r2) = c2.open_bi().await.unwrap();
        login(&mut s1, &mut r1, "Target").await;
        login(&mut s2, &mut r2, "Observer").await;
        let initial = snapshot(&mut r2, 0).await;
        // Use the natural surface and a regular sandbox teleport. The long
        // lane starts outside sight but inside unobstructed swing range.
        let (start, [x, y, z]) = if audible {
            // Seed 200, one metre down the western slope. 13 horizontal
            // cells plus one vertical cell leaves exactly one sound unit.
            let start = initial
                .actors
                .iter()
                .find(|a| a.kind == 1 && a.position[0] == 42.5 && a.position[2] == 24.5)
                .unwrap();
            (start, [29.1, 27., 24.5])
        } else {
            let world = manager.lock().await;
            initial
                .actors
                .iter()
                .filter(|a| a.kind == 1)
                .find_map(|a| {
                    let [x, y, z] = a.position;
                    [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)]
                        .into_iter()
                        .find_map(|(dx, dz)| {
                            let at = |i: f32| [x + i * dx, y, z + i * dz];
                            (1..=3)
                                .all(|i| {
                                    let p = at(i as f32);
                                    let [u, v, w] = p.map(|f| f.floor() as i32);
                                    world.terrain.solid([u, v - 1, w])
                                        && !exa_simulation::overlaps_grid(p, &world.terrain)
                                })
                                .then_some((a, at(3.)))
                        })
                })
                .expect("clear pursuit lane")
        };
        write_message(
            &mut s1,
            &ClientMessage::Chat3d {
                text: format!("/tp {x} {y} {z}"),
            },
        )
        .await
        .unwrap();
        if audible {
            let mut quiet = 0;
            while quiet < 14 {
                let s = snapshot(&mut r1, 0).await;
                if exa_simulation::distance(s.body.position, [x, y, z]) < 0.01 {
                    let idle = s.actors.iter().find(|a| a.id == start.id).unwrap();
                    assert!(exa_simulation::distance(idle.position, start.position) < 0.01);
                    quiet += 1;
                }
            }
            write_message(
                &mut s1,
                &ClientMessage::Input3d {
                    generation: 0,
                    seq: 1,
                    input: PlayerInput {
                        attack: true,
                        ..Default::default()
                    },
                },
            )
            .await
            .unwrap();
        }
        let (a, b) = tokio::join!(movement(&mut r1, start), movement(&mut r2, start));
        assert_eq!(a, b);
        eprintln!(
            "Matched pursuit id={} start={:?} end={:?} target={x},{y},{z}",
            start.id,
            start.position,
            a.last().unwrap().position
        );
        let remaining = |zombie: &Actor3d| exa_simulation::distance(zombie.position, [x, y, z]);
        if audible {
            assert!(a.iter().all(|actor| remaining(actor) > 13.));
        }
        assert!(a
            .windows(2)
            .all(|pair| remaining(&pair[1]) < remaining(&pair[0])));
        c1.close(0u32.into(), b"done");
        c2.close(0u32.into(), b"done");
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    })
    .await
    .expect("pursuit snapshots timed out");
}

#[tokio::test]
async fn road_bridge_and_steps_sync_over_quic() {
    tokio::time::timeout(Duration::from_secs(35), async {
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let manager = Arc::new(Mutex::new(VoxelWorld::new(200).unwrap()));
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, manager, async {
            let _ = stopped.await;
        }));
        let mut peers = Vec::new();
        for (name, x, z) in [("Walker", 29.5, 25.5), ("Observer", 35.5, 24.5)] {
            let (ep, conn) = connect_endpoint(address, cert.clone()).await.unwrap();
            let (mut tx, mut rx) = conn.open_bi().await.unwrap();
            let id = login(&mut tx, &mut rx, name).await;
            write_message(
                &mut tx,
                &ClientMessage::Chat3d {
                    text: format!("/tp {x} 27 {z}"),
                },
            )
            .await
            .unwrap();
            let mut grid = exa_simulation::grid::Grid::unknown();
            let start = loop {
                match read_message(&mut rx).await.unwrap() {
                    ServerMessage::Chunk3d { origin, blocks } => {
                        assert!(grid.apply_chunk(origin, &blocks))
                    }
                    ServerMessage::UnloadColumn { column } => grid.unload_column(column),
                    ServerMessage::World3d(frame)
                        if (frame.snapshot.body.position[0] - x).abs() < 0.01
                            && frame.snapshot.body.grounded
                            && grid.nearby_known([41.5, 27., 25.5]) =>
                    {
                        break frame.snapshot.body
                    }
                    _ => {}
                }
            };
            assert_eq!(grid.get([32, 26, 25]), PLANK);
            assert!(road_step(grid.get([41, 27, 25])));
            peers.push((ep, conn, tx, rx, id, grid, start));
        }
        let (_e2, c2, _s2, mut r2, _, _, _) = peers.pop().unwrap();
        let (_e1, c1, mut s1, mut r1, id, map, mut predicted) = peers.pop().unwrap();
        let input = PlayerInput {
            strafe: 1.,
            ..Default::default()
        };
        for seq in 1..=125 {
            write_message(
                &mut s1,
                &ClientMessage::Input3d {
                    generation: 0,
                    seq,
                    input,
                },
            )
            .await
            .unwrap();
            exa_simulation::step_in_grid(&mut predicted, input, &map, &[]);
            let (actual, _) = tokio::join!(snapshot(&mut r1, seq), snapshot(&mut r2, 0));
            assert!(!actual.flying);
            assert!(
                exa_simulation::distance(actual.body.position, predicted.position) < 0.03,
                "seq={seq} {:?} {:?}",
                actual.body,
                predicted
            );
        }
        assert!(predicted.position[0] > 46.0 && predicted.position[1] > 28.9);
        loop {
            let frame = snapshot(&mut r2, 0).await;
            if frame.actors.iter().any(|a| {
                a.id == id && exa_simulation::distance(a.position, predicted.position) < 0.03
            }) {
                break;
            }
        }
        c1.close(0u32.into(), b"done");
        c2.close(0u32.into(), b"done");
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    })
    .await
    .expect("bridge walk timed out");
}

#[tokio::test]
async fn keep_guard_is_shared_and_stays_dead_across_travel_reconnect_and_restart() {
    use std::cell::Cell;

    const ID: u32 = 0x817e780c;
    const EAST: &str = "/tp -379.5 34 201.5";
    fn guard(s: &Snapshot3d) -> Option<Actor3d> {
        let mut found = s.actors.iter().filter(|a| a.id == ID);
        let actor = found.next().cloned();
        assert!(found.next().is_none());
        actor
    }
    fn assert_initial_guard(s: &Snapshot3d) {
        let actor = guard(s).unwrap();
        assert_eq!((actor.kind, actor.hp, actor.max_hp), (1, 30, 30));
        assert!(exa_simulation::distance(actor.position, [-384.5, 34., 201.5]) < 0.01);
    }
    async fn travel(
        send: &mut quinn::SendStream,
        recv: &mut quinn::RecvStream,
        text: &str,
        x: f32,
    ) -> Snapshot3d {
        write_message(send, &ClientMessage::Chat3d { text: text.into() })
            .await
            .unwrap();
        loop {
            let s = snapshot(recv, 0).await;
            if (s.body.position[0] - x).abs() < 0.1 {
                return s;
            }
        }
    }
    async fn fight(
        recv: &mut quinn::RecvStream,
        mut attack: Option<&mut quinn::SendStream>,
    ) -> Vec<Actor3d> {
        let mut hits = vec![];
        let mut seq = 0;
        let mut hp = 30;
        loop {
            // Check every hit, even while waiting for the previous input's acknowledgement.
            let s = snapshot(recv, 0).await;
            let Some(a) = guard(&s) else {
                assert_eq!(hp, 10);
                assert!(s.body.position[0] < -370. && s.hp > 0);
                return hits;
            };
            if a.hp != hp {
                assert_eq!(a.hp, hp - 10);
                hp = a.hp;
                hits.push(a.clone());
            }
            if let Some(tx) = attack.as_deref_mut() {
                if s.seq >= seq && exa_simulation::distance(a.position, s.body.position) < 2.45 {
                    seq += 1;
                    write_message(
                        tx,
                        &ClientMessage::Input3d {
                            generation: 0,
                            seq,
                            input: PlayerInput {
                                yaw: -std::f32::consts::FRAC_PI_2,
                                pitch: -0.35,
                                attack: true,
                                ..Default::default()
                            },
                        },
                    )
                    .await
                    .unwrap();
                }
            }
        }
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/r4-e2")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("world.bin");
    tokio::time::timeout(Duration::from_secs(45), async {
        for restarted in [false, true] {
            let world = VoxelWorld::open_or_create(&path, GameMode::Sandbox).unwrap();
            let manager = Arc::new(Mutex::new(world));
            let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
            let address = endpoint.local_addr().unwrap();
            let (stop, stopped) = oneshot::channel();
            let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
                let _ = stopped.await;
            }));
            let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
            let (_e2, c2) = connect_endpoint(address, cert.clone()).await.unwrap();
            let (mut s1, mut r1) = c1.open_bi().await.unwrap();
            let (mut s2, mut r2) = c2.open_bi().await.unwrap();
            login_uuid(&mut s1, &mut r1, "Hunter", [1; 16]).await;
            if !restarted {
                // Each peer owns its stream for the entire scenario. Check milestones
                // between complete snapshots so neither reader abandons a partial frame.
                let scout_ready = Cell::new(false);
                let hunter_done = Cell::new(false);
                let scout = async {
                    login_uuid(&mut s2, &mut r2, "Scout", [2; 16]).await;
                    let west = travel(&mut s2, &mut r2, "/tp -387.5 34 201.5", -387.5).await;
                    assert_initial_guard(&west);
                    scout_ready.set(true);
                    let hits = fight(&mut r2, None).await;
                    // Stay behind the wall throughout Hunter's trip and reconnect.
                    while !hunter_done.get() {
                        assert!(guard(&snapshot(&mut r2, 0).await).is_none());
                    }
                    hits
                };
                let hunter = async {
                    while !scout_ready.get() {
                        snapshot(&mut r1, 0).await;
                    }
                    let outside = travel(&mut s1, &mut r1, "/tp -370.5 34 201.5", -370.5).await;
                    assert_initial_guard(&outside);
                    for _ in 0..16 {
                        assert!(
                            exa_simulation::distance(
                                guard(&snapshot(&mut r1, 0).await).unwrap().position,
                                [-384.5, 34., 201.5]
                            ) < 0.01
                        );
                    }
                    travel(&mut s1, &mut r1, EAST, -379.5).await;
                    let hits = fight(&mut r1, Some(&mut s1)).await;
                    write_message(
                        &mut s1,
                        &ClientMessage::Chat3d {
                            text: "/spawn".into(),
                        },
                    )
                    .await
                    .unwrap();
                    while snapshot(&mut r1, 0).await.body.position[0] < 0. {}
                    for _ in 0..16 {
                        assert!(guard(&snapshot(&mut r1, 0).await).is_none());
                    }
                    let returned = travel(&mut s1, &mut r1, EAST, -379.5).await;
                    assert!(guard(&returned).is_none());
                    c1.close(0u32.into(), b"reconnect");
                    while manager.lock().await.player_count() != 1 {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                    let (_e3, c3) = connect_endpoint(address, cert).await.unwrap();
                    let (mut s3, mut r3) = c3.open_bi().await.unwrap();
                    login_uuid(&mut s3, &mut r3, "Hunter", [1; 16]).await;
                    let s = snapshot(&mut r3, 0).await;
                    assert!((s.body.position[0] + 379.5).abs() < 0.1 && guard(&s).is_none());
                    c3.close(0u32.into(), b"done");
                    hunter_done.set(true);
                    hits
                };
                let (a, b) = tokio::join!(hunter, scout);
                assert_eq!(a, b);
                assert!(a.iter().all(|n| n.position[0] > -384.));
                println!("shared hits={a:?}");
            } else {
                async fn check_reopened(rx: &mut quinn::RecvStream, x: f32, done: &Cell<u8>) {
                    // Keep checking the faster stream until both have seen 16 snapshots.
                    let mut seen = 0;
                    while done.get() < 2 {
                        let s = snapshot(rx, 0).await;
                        assert!((s.body.position[0] - x).abs() < 0.1 && guard(&s).is_none());
                        seen += 1;
                        if seen == 16 {
                            done.set(done.get() + 1);
                        }
                    }
                }
                let done = Cell::new(0);
                tokio::join!(check_reopened(&mut r1, -379.5, &done), async {
                    login_uuid(&mut s2, &mut r2, "Scout", [2; 16]).await;
                    check_reopened(&mut r2, -387.5, &done).await;
                });
                assert_eq!(
                    manager.lock().await.terrain.get([-385, 34, 198]),
                    FurnitureKind::Toolbox.block(FurnitureFacing::PosX)
                );
                c1.close(0u32.into(), b"done");
            }
            c2.close(0u32.into(), b"done");
            while manager.lock().await.player_count() != 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            stop.send(()).unwrap();
            server.await.unwrap().unwrap();
            assert!(path.exists());
        }
    })
    .await
    .expect("guard lifecycle timed out");
}
