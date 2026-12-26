//! Verified QUIC framing, login, backpressure and worker termination.
use super::*;
use exa_client_session::network_client::{NetworkEvent, QuicSession, Transport};
use exa_server::network::make_server_endpoint;

#[tokio::test]
async fn client_frames_match_length_prefixed_quic_peer() -> anyhow::Result<()> {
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

fn identity_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/network-identities")
        .join(format!("{}.uuid", uuid::Uuid::new_v4()))
}

#[tokio::test]
async fn stalled_authority_bounds_client_inputs_and_resumes_without_disconnect() {
    tokio::time::timeout(Duration::from_secs(20), async {
        let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
        let (address, cert, server) = loopback::Server::start(manager.clone());
        let (_endpoint, connection) = connect_endpoint(address, cert).await.unwrap();
        let source = online::Connection::new();
        let (mut send, mut recv) = connection.open_bi().await.unwrap();
        let welcome = login_welcome(&mut send, &mut recv, "Flow control").await;
        let mut model = exa_client_state::voxel::Client3d::default();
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
        chat(&mut send, "recovered".into()).await;
        loop {
            let s = snapshot(&mut recv, last_sent).await;
            if s.log.iter().any(|entry| entry.text.contains("recovered")) {
                break;
            }
        }
        connection.close(0u32.into(), b"done");
        server.shutdown().await;
    })
    .await
    .expect("stalled authority recovery timed out");
}

#[tokio::test]
async fn stable_uuid_reconnects_after_rename_and_rejects_duplicate_online_identity() {
    let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
    let (address, cert, server) = loopback::Server::start(manager.clone());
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
    server.shutdown().await;
}

#[tokio::test]
async fn quic_transport_delivers_3d_snapshots_and_closes_remote_session() {
    let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
    let (address, cert, server) = loopback::Server::start(manager.clone());
    let identity = identity_path();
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
    server.shutdown().await;
}

#[tokio::test]
async fn old_protocol_cannot_join_the_3d_world() {
    assert_eq!(PROTOCOL_VERSION, 37);
    let manager = Arc::new(Mutex::new(VoxelWorld::new(1).unwrap()));
    let (address, cert, server) = loopback::Server::start(manager.clone());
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
    server.shutdown().await;
}

#[tokio::test]
async fn wrong_certificate_is_rejected_and_missing_file_surfaces_asynchronously() {
    let (_other, wrong_cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
    let manager = Arc::new(Mutex::new(VoxelWorld::new(1).unwrap()));
    let (address, _, server) = loopback::Server::start(manager.clone());
    assert!(connect_endpoint(address, wrong_cert).await.is_err());
    assert_eq!(manager.lock().await.player_count(), 0);
    let mut transport = QuicSession::connect_file_identity(
        address,
        "missing".into(),
        format!("target/nonexistent-certificate-{}.der", std::process::id()),
        identity_path(),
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
    server.shutdown().await;
}

async fn finished_with_backlog() -> anyhow::Result<QuicSession> {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse()?)?;
        let identity = identity_path();
        let session =
            QuicSession::connect_identity(endpoint.local_addr()?, "reader".into(), cert, identity)?;
        let connection = endpoint.accept().await.unwrap().await?;
        let (mut send, _login) = connection.accept_bi().await?;
        // Leave the UI idle until both payloads and the terminal reason are queued.
        for message in [
            ServerMessage::Pong { seq: 7 },
            ServerMessage::Pong { seq: 8 },
            ServerMessage::Error {
                code: 1,
                text: "end of test".into(),
            },
        ] {
            let bytes = rmp_serde::to_vec(&message)?;
            send.write_all(&u32::try_from(bytes.len())?.to_be_bytes())
                .await?;
            send.write_all(&bytes).await?;
        }
        let mut poll = tokio::time::interval(Duration::from_millis(5));
        while !session.finished() {
            poll.tick().await;
        }
        Ok::<_, anyhow::Error>(session)
    })
    .await?
}

#[tokio::test]
async fn peer_disconnect_drains_messages_in_order_before_one_reason() -> anyhow::Result<()> {
    let mut session = finished_with_backlog().await?;
    for expected in [7, 8] {
        assert!(matches!(
            session.poll(),
            Some(NetworkEvent::Message(ServerMessage::Pong { seq })) if seq == expected
        ));
    }
    assert!(matches!(
        session.poll(),
        Some(NetworkEvent::Disconnected(reason)) if reason == "end of test"
    ));
    assert!(session.poll().is_none());
    assert!(session.send(ClientMessage::Ping { seq: 9 }).is_err());
    Ok(())
}

#[tokio::test]
async fn local_close_discards_unread_messages_and_terminal_reason() -> anyhow::Result<()> {
    let mut session = finished_with_backlog().await?;
    session.close();
    session.close();
    assert!(
        session.poll().is_none(),
        "Retired session delivered an event"
    );
    assert!(session.send(ClientMessage::Ping { seq: 9 }).is_err());
    Ok(())
}
