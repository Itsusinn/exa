//! Protocol 37 QUIC ground delivery and Session publication boundaries.

use exa_client::session::Session;
use exa_protocol::{
    frontier::{
        frame::FrontierSnapshot,
        ground::{GroundPage, GroundState, GroundUpdate, MAX_ITEMS, PAGE_SIZE},
        notices::Notices,
        world::WorldFrame,
        PublicScene,
    },
    Actor3d, Body, ClientMessage, GameMode, GroundItem3d, ServerMessage, Snapshot3d,
};
use exa_server::{
    network::{make_server_endpoint, serve_endpoint},
    voxel::VoxelWorld,
};
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::sync::{oneshot, Mutex};

const PLAYER: u32 = 71;
const DEADLINE: Duration = Duration::from_secs(10);

fn isolated_path(label: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join("frontier-ground").join(format!(
        "{}-{}-{nonce}-{id}",
        std::process::id(),
        label
    ))
}

fn session_for(
    address: std::net::SocketAddr,
    certificate: &[u8],
    label: &str,
) -> anyhow::Result<Session> {
    let identity = isolated_path(label);
    fs::create_dir_all(identity.parent().unwrap())?;
    let cert_path = identity.with_extension("cert.der");
    fs::write(&cert_path, certificate)?;
    let mut session = Session::default();
    session.address = address.to_string();
    session.name = format!("d3g-{label}");
    session.identity_path = identity;
    session.certificate = cert_path.to_string_lossy().into_owned();
    session.connect();
    Ok(session)
}

fn row(id: u32) -> GroundItem3d {
    GroundItem3d {
        id,
        position: [id as f32 * 0.01, 3.0, -2.0],
        item_id: exa_protocol::FIELD_SUPPLIES.into(),
        instance: None,
    }
}

fn frame(tick: u64, ground: GroundUpdate) -> WorldFrame {
    let body = Body {
        position: [5.5, 4.0, 9.5],
        grounded: true,
        ..Body::default()
    };
    WorldFrame {
        snapshot: Snapshot3d {
            survival: None,
            seq: 0,
            body,
            flying: false,
            actors: vec![Actor3d {
                id: PLAYER,
                position: body.position,
                kind: 0,
                yaw: 0.0,
                hp: 100,
                max_hp: 100,
            }],
            items: Vec::new(),
            hp: 100,
            inventory: Default::default(),
            log: Vec::new(),
            container: None,
            container_error: String::new(),
        },
        frontier: FrontierSnapshot {
            tick,
            clock: Default::default(),
            scene: PublicScene::default(),
            notices: Notices::new(Vec::new()).unwrap(),
            private: None,
        },
        ground,
    }
}

fn inline_frame(tick: u64, rows: Vec<GroundItem3d>) -> WorldFrame {
    let mut world = frame(tick, GroundUpdate::Inline);
    world.snapshot.items = rows;
    world
}

async fn write_server(
    send: &mut quinn::SendStream,
    message: &ServerMessage,
) -> anyhow::Result<usize> {
    let encoded = rmp_serde::to_vec(message)?;
    write_bytes(send, &encoded).await
}

async fn write_bytes(send: &mut quinn::SendStream, encoded: &[u8]) -> anyhow::Result<usize> {
    let (prefix, body) = exa_codec::frame::encode(encoded)
        .ok_or_else(|| anyhow::anyhow!("server frame exceeds the legacy body limit"))?;
    let length = body.len();
    send.write_all(&prefix).await?;
    send.write_all(body).await?;
    Ok(length)
}

async fn read_login(recv: &mut quinn::RecvStream) -> anyhow::Result<ClientMessage> {
    let mut prefix = [0; exa_codec::frame::HEADER];
    recv.read_exact(&mut prefix).await?;
    let body = exa_codec::frame::decode(&prefix)
        .map_err(|error| anyhow::anyhow!("invalid Login length: {error:?}"))?;
    let mut bytes = body.buffer();
    recv.read_exact(&mut bytes).await?;
    let bytes = body
        .finish(bytes)
        .ok_or_else(|| anyhow::anyhow!("trailing or incomplete Login body"))?;
    Ok(rmp_serde::from_slice(&bytes)?)
}

async fn accept_session(
    endpoint: &quinn::Endpoint,
    certificate: &[u8],
    label: &str,
) -> anyhow::Result<(
    Session,
    quinn::Connection,
    quinn::SendStream,
    quinn::RecvStream,
    ClientMessage,
)> {
    let session = session_for(endpoint.local_addr()?, certificate, label)?;
    let incoming = tokio::time::timeout(DEADLINE, endpoint.accept())
        .await?
        .ok_or_else(|| anyhow::anyhow!("client endpoint closed"))?;
    let connection = tokio::time::timeout(DEADLINE, incoming).await??;
    let (send, mut recv) = tokio::time::timeout(DEADLINE, connection.accept_bi()).await??;
    let login = tokio::time::timeout(DEADLINE, read_login(&mut recv)).await??;
    anyhow::ensure!(
        matches!(login, ClientMessage::Login { version, .. } if version == exa_protocol::PROTOCOL_VERSION),
        "Session did not send the current Login"
    );
    Ok((session, connection, send, recv, login))
}

async fn pump_until(session: &mut Session, mut ready: impl FnMut(&Session) -> bool) {
    tokio::time::timeout(DEADLINE, async {
        while !ready(session) {
            session.tick();
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "Session receive timeout at ack {}",
            session.model.last_ack()
        )
    });
    session.tick();
}

#[tokio::test]
async fn controlled_quic_pages_are_private_until_matching_world_and_delta_commits(
) -> anyhow::Result<()> {
    let (endpoint, certificate) = make_server_endpoint("127.0.0.1:0".parse()?)?;
    let (mut session, connection, mut send, _client_recv, _) =
        accept_session(&endpoint, &certificate, "controlled").await?;
    let catalog = exa_server::items::registry()?.clone();
    for message in [
        ServerMessage::Welcome3d {
            player_id: PLAYER,
            seed: 1,
            rotation: [0.0; 2],
        },
        ServerMessage::ClockSync {
            mode: GameMode::Sandbox,
            clock: Default::default(),
        },
        ServerMessage::ItemCatalog(catalog.clone()),
    ] {
        write_server(&mut send, &message).await?;
    }
    pump_until(&mut session, |s| s.model.item_registry.is_some()).await;

    // The one source set is consumed page by page. No second 100k-row expected
    // vector or complete WorldFrame is retained by this peer.
    let rows: Vec<_> = (1..=MAX_ITEMS as u32).map(row).collect();
    let state = GroundState {
        player_id: PLAYER,
        tick: 1,
        total: MAX_ITEMS,
    };
    for offset in (0..24 * PAGE_SIZE).step_by(PAGE_SIZE) {
        let page = GroundPage::from_slice(PLAYER, 1, &rows, offset)
            .map_err(|error| anyhow::anyhow!("page construction: {error:?}"))?;
        page.validate_for(state, offset, &catalog)
            .map_err(|error| anyhow::anyhow!("page validation: {error:?}"))?;
        let size = write_server(&mut send, &ServerMessage::GroundPage(page)).await?;
        anyhow::ensure!(size <= exa_codec::frame::MAX_BODY);
    }
    barrier(&mut session, &mut send, 160).await?;
    let offset = 24 * PAGE_SIZE;
    let last = GroundPage::from_slice(PLAYER, 1, &rows, offset)
        .map_err(|error| anyhow::anyhow!("last page construction: {error:?}"))?;
    last.validate_for(state, offset, &catalog)
        .map_err(|error| anyhow::anyhow!("last page validation: {error:?}"))?;
    let last_size = write_server(&mut send, &ServerMessage::GroundPage(last)).await?;
    anyhow::ensure!(last_size <= exa_codec::frame::MAX_BODY);
    barrier(&mut session, &mut send, 176).await?;
    let body_size = write_server(
        &mut send,
        &ServerMessage::World3d(Box::new(frame(1, GroundUpdate::Paged { total: MAX_ITEMS }))),
    )
    .await?;
    anyhow::ensure!(body_size <= exa_codec::frame::MAX_BODY);
    pump_until(&mut session, |s| s.model.ground_items().len() == MAX_ITEMS).await;
    assert_eq!(session.model.ground_items()[0].id, 1);
    assert_eq!(
        session.model.ground_items()[MAX_ITEMS - 1].id,
        MAX_ITEMS as u32
    );
    assert_eq!(session.model.online().unwrap().tick(), Some(1));
    assert_eq!(session.model.ground_items(), rows);
    drop(rows);

    let removed: Vec<_> = (1..=16).collect();
    write_server(
        &mut send,
        &ServerMessage::World3d(Box::new(frame(
            2,
            GroundUpdate::Delta {
                base_tick: 1,
                before: MAX_ITEMS,
                removed,
            },
        ))),
    )
    .await?;
    pump_until(&mut session, |s| {
        s.model.online().unwrap().tick() == Some(2)
    })
    .await;
    assert_eq!(session.model.ground_items().len(), MAX_ITEMS - 16);
    assert_eq!(session.model.ground_items()[0].id, 17);
    assert!(session
        .model
        .ground_items()
        .iter()
        .enumerate()
        .all(|(n, item)| item.id as usize == n + 17));
    connection.close(0u32.into(), b"done");
    Ok(())
}

#[tokio::test]
async fn normal_voxel_server_session_receives_ground_and_reconnects_same_identity(
) -> anyhow::Result<()> {
    let save = isolated_path("real-world-save").with_extension("bin");
    let world = VoxelWorld::open_or_create(&save, GameMode::Survival)?;
    let manager = Arc::new(Mutex::new(world));
    let (endpoint, certificate) = make_server_endpoint("127.0.0.1:0".parse()?)?;
    let address = endpoint.local_addr()?;
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(serve_endpoint(endpoint, manager.clone(), async {
        let _ = stopped.await;
    }));

    let mut session = session_for(address, &certificate, "real-world")?;
    pump_until(&mut session, |s| {
        s.model
            .online()
            .is_some_and(|online| online.tick().is_some())
    })
    .await;
    let online = session.model.online().unwrap();
    let player_id = online.source().player_id;
    let tick = online.tick().unwrap();
    assert!(online.scene().is_some());
    let private = online.private().expect("survival frame has private state");
    assert_eq!(private.player_id, player_id);
    assert!(!session.model.ground_items().is_empty());

    let identity = fs::read(&session.identity_path)?;
    let old_source = online.source().connection;
    session.disconnect();
    tokio::time::timeout(DEADLINE, async {
        while manager.lock().await.player_count() != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    session.connect();
    pump_until(&mut session, |s| {
        s.model
            .online()
            .is_some_and(|online| online.tick().is_some_and(|next| next >= tick))
    })
    .await;
    let online = session.model.online().unwrap();
    assert_eq!(fs::read(&session.identity_path)?, identity);
    assert_ne!(online.source().connection, old_source);
    assert_ne!(online.source().player_id, player_id);
    assert_eq!(
        online.private().unwrap().player_id,
        online.source().player_id
    );
    assert!(online.scene().is_some());
    assert!(online.private().is_some());
    assert!(!session.model.ground_items().is_empty());

    let _ = stop.send(());
    server.await??;
    Ok(())
}

#[tokio::test]
async fn threshold_crossing_from_1025_paged_rows_to_1024_inline_rows_is_visible(
) -> anyhow::Result<()> {
    let (endpoint, certificate) = make_server_endpoint("127.0.0.1:0".parse()?)?;
    let (mut session, connection, mut send, _client_recv, _) =
        accept_session(&endpoint, &certificate, "threshold").await?;
    let catalog = exa_server::items::registry()?.clone();
    for message in [
        ServerMessage::Welcome3d {
            player_id: PLAYER,
            seed: 2,
            rotation: [0.0; 2],
        },
        ServerMessage::ClockSync {
            mode: GameMode::Sandbox,
            clock: Default::default(),
        },
        ServerMessage::ItemCatalog(catalog.clone()),
    ] {
        write_server(&mut send, &message).await?;
    }
    pump_until(&mut session, |s| s.model.item_registry.is_some()).await;
    let rows: Vec<_> = (1..=1025).map(row).collect();
    let page = GroundPage::from_slice(PLAYER, 1, &rows, 0)
        .map_err(|error| anyhow::anyhow!("page construction: {error:?}"))?;
    let first_state = GroundState {
        player_id: PLAYER,
        tick: 1,
        total: 1025,
    };
    page.validate_for(first_state, 0, &catalog)
        .map_err(|error| anyhow::anyhow!("page validation: {error:?}"))?;
    write_server(&mut send, &ServerMessage::GroundPage(page)).await?;
    write_server(
        &mut send,
        &ServerMessage::World3d(Box::new(frame(1, GroundUpdate::Paged { total: 1025 }))),
    )
    .await?;
    pump_until(&mut session, |s| s.model.ground_items().len() == 1025).await;

    write_server(
        &mut send,
        &ServerMessage::World3d(Box::new(inline_frame(2, rows[1..].to_vec()))),
    )
    .await?;
    pump_until(&mut session, |s| {
        s.model.online().unwrap().tick() == Some(2)
    })
    .await;
    assert_eq!(session.model.ground_items().len(), 1024);
    assert_eq!(session.model.ground_items()[0].id, 2);
    connection.close(0u32.into(), b"done");
    Ok(())
}

#[tokio::test]
async fn staged_pages_with_a_mismatched_world_tick_disconnect_without_publication(
) -> anyhow::Result<()> {
    let (endpoint, certificate) = make_server_endpoint("127.0.0.1:0".parse()?)?;
    let (mut session, connection, mut send, _client_recv, _) =
        accept_session(&endpoint, &certificate, "bad-final").await?;
    let catalog = exa_server::items::registry()?.clone();
    for message in [
        ServerMessage::Welcome3d {
            player_id: PLAYER,
            seed: 3,
            rotation: [0.0; 2],
        },
        ServerMessage::ClockSync {
            mode: GameMode::Sandbox,
            clock: Default::default(),
        },
        ServerMessage::ItemCatalog(catalog),
    ] {
        write_server(&mut send, &message).await?;
    }
    pump_until(&mut session, |s| s.model.item_registry.is_some()).await;
    let rows: Vec<_> = (1..=1025).map(row).collect();
    let wrong_tick = GroundPage::from_slice(PLAYER, 2, &rows, 0)
        .map_err(|error| anyhow::anyhow!("page construction: {error:?}"))?;
    write_server(&mut send, &ServerMessage::GroundPage(wrong_tick)).await?;
    write_server(
        &mut send,
        &ServerMessage::World3d(Box::new(frame(1, GroundUpdate::Paged { total: 1025 }))),
    )
    .await?;
    pump_until(&mut session, |s| s.model.online().is_none()).await;
    assert!(session.model.ground_items().is_empty());
    assert!(!session.status.contains("Connected / 3D world"));
    connection.close(0u32.into(), b"done");
    Ok(())
}

#[tokio::test]
async fn interrupted_pages_are_discarded_before_same_identity_reconnect() -> anyhow::Result<()> {
    let (endpoint, certificate) = make_server_endpoint("127.0.0.1:0".parse()?)?;
    let (mut session, old_connection, mut old_send, _old_recv, old_login) =
        accept_session(&endpoint, &certificate, "interrupted").await?;
    let catalog = exa_server::items::registry()?.clone();
    for message in [
        ServerMessage::Welcome3d {
            player_id: PLAYER,
            seed: 4,
            rotation: [0.0; 2],
        },
        ServerMessage::ClockSync {
            mode: GameMode::Sandbox,
            clock: Default::default(),
        },
        ServerMessage::ItemCatalog(catalog.clone()),
    ] {
        write_server(&mut old_send, &message).await?;
    }
    pump_until(&mut session, |s| s.model.item_registry.is_some()).await;
    let old_source = session.frontier_source().unwrap();
    let rows: Vec<_> = (1..=PAGE_SIZE as u32 + 1).map(row).collect();
    let partial = GroundPage::from_slice(PLAYER, 1, &rows, 0)
        .map_err(|error| anyhow::anyhow!("page construction: {error:?}"))?;
    write_server(&mut old_send, &ServerMessage::GroundPage(partial)).await?;
    // Wait until the client has consumed the page before severing the stream.
    barrier(&mut session, &mut old_send, 192).await?;
    old_connection.close(0u32.into(), b"drop during page set");
    pump_until(&mut session, |s| s.model.online().is_none()).await;
    assert!(session.model.ground_items().is_empty());

    session.connect();
    let incoming = tokio::time::timeout(DEADLINE, endpoint.accept())
        .await?
        .ok_or_else(|| anyhow::anyhow!("endpoint closed during reconnect"))?;
    let connection = tokio::time::timeout(DEADLINE, incoming).await??;
    let (mut send, mut recv) = tokio::time::timeout(DEADLINE, connection.accept_bi()).await??;
    let new_login = tokio::time::timeout(DEADLINE, read_login(&mut recv)).await??;
    let (old_uuid, new_uuid) = match (old_login, new_login) {
        (
            ClientMessage::Login {
                player_uuid: old, ..
            },
            ClientMessage::Login {
                player_uuid: new,
                version,
                ..
            },
        ) if version == exa_protocol::PROTOCOL_VERSION => (old, new),
        _ => anyhow::bail!("reconnect did not reuse the current login identity"),
    };
    assert_eq!(old_uuid, new_uuid);
    for message in [
        ServerMessage::Welcome3d {
            player_id: PLAYER,
            seed: 4,
            rotation: [0.0; 2],
        },
        ServerMessage::ClockSync {
            mode: GameMode::Sandbox,
            clock: Default::default(),
        },
        ServerMessage::ItemCatalog(catalog),
        ServerMessage::World3d(Box::new(frame(1, GroundUpdate::Inline))),
    ] {
        write_server(&mut send, &message).await?;
    }
    pump_until(&mut session, |s| {
        s.model
            .online()
            .is_some_and(|online| online.tick() == Some(1))
    })
    .await;
    assert_ne!(session.frontier_source().unwrap(), old_source);
    assert!(session.model.ground_items().is_empty());
    connection.close(0u32.into(), b"done");
    Ok(())
}

#[tokio::test]
async fn legacy_v36_bare_world_payload_ends_the_v37_session_without_fallback() -> anyhow::Result<()>
{
    let (endpoint, certificate) = make_server_endpoint("127.0.0.1:0".parse()?)?;
    let (mut session, connection, mut send, _client_recv, _) =
        accept_session(&endpoint, &certificate, "legacy-wire").await?;
    let catalog = exa_server::items::registry()?.clone();
    for message in [
        ServerMessage::Welcome3d {
            player_id: PLAYER,
            seed: 5,
            rotation: [0.0; 2],
        },
        ServerMessage::ClockSync {
            mode: GameMode::Sandbox,
            clock: Default::default(),
        },
        ServerMessage::ItemCatalog(catalog),
    ] {
        write_server(&mut send, &message).await?;
    }
    pump_until(&mut session, |s| s.model.item_registry.is_some()).await;
    // v36 externally tagged enum with an eleven-field bare snapshot.
    let snapshot = frame(1, GroundUpdate::Inline).snapshot;
    let bytes = rmp_serde::to_vec(&std::collections::BTreeMap::from([("World3d", snapshot)]))?;
    assert!(bytes.starts_with(b"\x81\xa7World3d\x9b"));
    assert!(rmp_serde::from_slice::<ServerMessage>(&bytes).is_err());
    write_bytes(&mut send, &bytes).await?;
    pump_until(&mut session, |s| s.model.online().is_none()).await;
    assert!(session.model.ground_items().is_empty());
    assert!(!session.status.contains("Connected / 3D world"));
    connection.close(0u32.into(), b"done");
    Ok(())
}

#[test]
fn page_builder_obeys_wire_page_and_one_mib_budgets_without_a_second_full_set() {
    let rows: Vec<_> = (1..=MAX_ITEMS as u32).map(row).collect();
    let state = GroundState {
        player_id: PLAYER,
        tick: 1,
        total: rows.len(),
    };
    let mut measured = Vec::with_capacity(25);
    for offset in (0..rows.len()).step_by(PAGE_SIZE) {
        let page = GroundPage::from_slice(PLAYER, 1, &rows, offset).unwrap();
        let catalog = exa_server::items::registry().unwrap();
        page.validate_for(state, offset, catalog).unwrap();
        let bytes = rmp_serde::to_vec(&ServerMessage::GroundPage(page)).unwrap();
        assert!(bytes.len() <= exa_codec::frame::MAX_BODY);
        measured.push(bytes.len());
    }
    assert_eq!(measured.len(), 25);
    assert!(measured
        .iter()
        .all(|size| *size <= exa_codec::frame::MAX_BODY));
    assert!(exa_codec::frame::encode(&vec![0; exa_codec::frame::MAX_BODY + 1]).is_none());
}

async fn barrier(
    session: &mut Session,
    send: &mut quinn::SendStream,
    x: i32,
) -> anyhow::Result<()> {
    let origin = [x, 0, 160];
    write_server(
        send,
        &ServerMessage::Chunk3d {
            origin,
            blocks: vec![0; 4096],
        },
    )
    .await?;
    pump_until(session, |s| s.model.terrain.blocks.contains_key(&origin)).await;
    assert!(session.model.ground_items().is_empty());
    assert_eq!(session.model.online().unwrap().tick(), None);
    Ok(())
}

#[tokio::test]
async fn invalid_ground_batches_disconnect_before_publication() -> anyhow::Result<()> {
    let rows: Vec<_> = (1..=PAGE_SIZE as u32 + 1).map(row).collect();
    let total = rows.len();
    let page = |id, offset| {
        ServerMessage::GroundPage(GroundPage::from_slice(id, 1, &rows, offset).unwrap())
    };
    let first = page(PLAYER, 0);
    let last = page(PLAYER, PAGE_SIZE);
    let mut bad_item = rows.clone();
    bad_item[0].item_id = exa_protocol::CROWBAR.into();
    let invalid =
        ServerMessage::GroundPage(GroundPage::from_slice(PLAYER, 1, &bad_item, 0).unwrap());
    for (case, messages, reason) in [
        ("order", vec![last.clone()], "Offset"),
        ("duplicate", vec![first.clone(), first.clone()], "Offset"),
        ("recipient", vec![page(PLAYER + 1, 0)], "PlayerId"),
        (
            "missing",
            vec![
                first.clone(),
                ServerMessage::World3d(Box::new(frame(1, GroundUpdate::Paged { total }))),
            ],
            "Incomplete",
        ),
        ("extra", vec![first, last.clone(), last], "UnexpectedPage"),
        ("catalog", vec![invalid], "Instance"),
        ("length", vec![], "PageLength"),
    ] {
        let (endpoint, certificate) = make_server_endpoint("127.0.0.1:0".parse()?)?;
        let (mut session, _connection, mut send, _recv, _) =
            accept_session(&endpoint, &certificate, case).await?;
        for message in [
            ServerMessage::Welcome3d {
                player_id: PLAYER,
                seed: 5,
                rotation: [0.; 2],
            },
            ServerMessage::ClockSync {
                mode: GameMode::Sandbox,
                clock: Default::default(),
            },
            ServerMessage::ItemCatalog(exa_server::items::registry()?.clone()),
        ] {
            write_server(&mut send, &message).await?;
        }
        pump_until(&mut session, |s| s.model.item_registry.is_some()).await;
        if case == "length" {
            let raw = std::collections::BTreeMap::from([(
                "GroundPage",
                (PLAYER, 1u64, total, 0usize, &rows[..PAGE_SIZE - 1]),
            )]);
            write_bytes(&mut send, &rmp_serde::to_vec(&raw)?).await?;
        }
        for message in messages {
            write_server(&mut send, &message).await?;
        }
        pump_until(&mut session, |s| s.model.online().is_none()).await;
        assert!(!session.connected());
        assert!(session.model.ground_items().is_empty());
        assert!(
            session.status.contains(reason),
            "{case}: unexpected disconnect reason"
        );
    }
    Ok(())
}

#[tokio::test]
async fn authoritative_sandbox_delivers_every_ground_row_and_advances() -> anyhow::Result<()> {
    // A second invocation can load the maximum batch exported by the server's
    // max_sync_batch test. Load only, never attach a writable checkpoint path.
    let (world, total) = match std::env::var_os("EXA_GROUND_FIXTURE") {
        Some(file) => (VoxelWorld::load(std::path::Path::new(&file))?, MAX_ITEMS),
        None => (VoxelWorld::new(12345)?, 1),
    };
    let manager = Arc::new(Mutex::new(world));
    let (endpoint, certificate) = make_server_endpoint("127.0.0.1:0".parse()?)?;
    let address = endpoint.local_addr()?;
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(serve_endpoint(endpoint, manager, async {
        let _ = stopped.await;
    }));
    let mut session = session_for(address, &certificate, "sandbox")?;
    pump_until(&mut session, |s| {
        s.model.online().is_some_and(|o| o.tick().is_some())
    })
    .await;
    let state = session.model.online().unwrap().ground_state().unwrap();
    assert_eq!(state.total, total);
    assert_eq!(session.model.ground_items().len(), total);
    for (index, item) in session.model.ground_items().iter().enumerate() {
        assert_eq!(item.id as usize, index + 1);
        assert_eq!(item.item_id, exa_protocol::FIELD_SUPPLIES);
        assert!(item.instance.is_none());
        if total == MAX_ITEMS {
            assert_eq!(item.position, [38.5, 7., 31.5]);
        }
    }
    pump_until(&mut session, |s| {
        s.model
            .online()
            .is_some_and(|o| o.tick().is_some_and(|t| t > state.tick))
    })
    .await;
    assert_eq!(session.model.ground_items().len(), total);
    println!(
        "authoritative QUIC session rows={total} tick={} next={}",
        state.tick,
        session.model.online().unwrap().tick().unwrap()
    );
    session.disconnect();
    let _ = stop.send(());
    server.await??;
    Ok(())
}
