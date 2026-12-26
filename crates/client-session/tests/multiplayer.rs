//! Common QUIC helpers and the negative streaming checkpoint shared with desktop tests.
#[path = "support/loopback.rs"]
mod loopback;
use exa_client_session::network_client::{connect_endpoint, read_message, write_message};
use exa_protocol::*;
use exa_server::voxel::VoxelWorld;
use std::{sync::Arc, time::Duration};
use tokio::sync::Mutex;

#[path = "support/online.rs"]
mod online;

#[path = "multiplayer/crafting.rs"]
mod crafting;
#[path = "multiplayer/exploration.rs"]
mod exploration;
#[path = "multiplayer/storage.rs"]
mod storage;
#[path = "multiplayer/succession.rs"]
mod succession;
#[path = "multiplayer/survival.rs"]
mod survival;
#[path = "multiplayer/transport.rs"]
mod transport;
#[path = "multiplayer/utility.rs"]
mod utility;
#[path = "multiplayer/world.rs"]
mod world;

fn world_path(suite: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(suite);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{}.bin", uuid::Uuid::new_v4()))
}

async fn chat(send: &mut quinn::SendStream, text: String) {
    write_message(send, &ClientMessage::Chat3d { text })
        .await
        .unwrap();
}

async fn sandbox_input(send: &mut quinn::SendStream, seq: u32, input: PlayerInput) {
    write_message(
        send,
        &ClientMessage::Input3d {
            generation: 0,
            seq,
            input,
        },
    )
    .await
    .unwrap();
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

        let (address, cert, server) = loopback::Server::start(manager.clone());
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
        let mut model = exa_client_state::voxel::Client3d::default();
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
        model = exa_client_state::voxel::Client3d::default();
        online::receive(&mut model, source2, welcome2);
        while !model.ready {
            online::receive(&mut model, source2, read_message(&mut recv2).await.unwrap());
        }
        assert!((model.body.position[0] - final_body.position[0]).abs() < 0.1);
        assert!(model.terrain.has_column([-3, 2]));
        c2.close(0u32.into(), b"done");
        server.shutdown().await;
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
