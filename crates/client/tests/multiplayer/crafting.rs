use super::*;
use exa_client::session::Session;

#[path = "crafting/lifecycle.rs"]
mod lifecycle;
#[path = "crafting/pair.rs"]
mod pair;
#[path = "crafting/stock.rs"]
mod stock;

fn case_root(name: &str) -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/r5-d3-validation/quic")
        .join(name)
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&root).unwrap();
    root
}

async fn connect_session(
    root: &std::path::Path,
    address: std::net::SocketAddr,
    cert: &[u8],
) -> Session {
    let path = root.join("server.cert.der");
    std::fs::write(&path, cert).unwrap();
    let mut alice = Session::default();
    alice.address = address.to_string();
    alice.name = "Alice".into();
    alice.identity_path = root.join("alice.uuid");
    alice.certificate = path.to_str().unwrap().into();
    alice.connect();
    let mut poll = tokio::time::interval(Duration::from_millis(5));
    while !alice.model.ready {
        poll.tick().await;
        alice.tick();
        assert!(
            alice.connected(),
            "Session check failed at ack {}",
            alice.model.last_ack()
        );
    }
    alice
}

// Observe the actual wire prefix independently of Session's duplicate suppression.
async fn verify_catalog(recv: &mut quinn::RecvStream, alice: &Session) {
    assert!(matches!(
        read_message(recv).await.unwrap(),
        ServerMessage::ClockSync {
            mode: GameMode::Survival,
            ..
        }
    ));
    let ServerMessage::ItemCatalog(items) = read_message(recv).await.unwrap() else {
        panic!("missing item catalog")
    };
    let ServerMessage::RecipeCatalog(rows) = read_message(recv).await.unwrap() else {
        panic!("missing recipe catalog")
    };
    assert_eq!(items.iter().len(), 63);
    assert_eq!(&items, exa_server::items::registry().unwrap());
    let table = RecipePracticeTable::new(&items, rows.definitions, rows.practice).unwrap();
    assert_eq!(table.iter().len(), 38);
    assert_eq!(table.practice_entries().len(), 38);
    assert_eq!(&table, exa_server::recipes::practice_table().unwrap());
    assert_eq!(alice.recipe_table().unwrap(), &table);
}

async fn through_input(recv: &mut quinn::RecvStream, seq: u32) -> Snapshot3d {
    loop {
        match read_message(recv).await.unwrap() {
            ServerMessage::World3d(frame) if frame.snapshot.seq >= seq => return frame.snapshot,
            ServerMessage::RecipeCatalog(_) | ServerMessage::ItemCatalog(_) => {
                panic!("duplicate login catalog")
            }
            _ => {}
        }
    }
}

async fn barrier(
    send: &mut quinn::SendStream,
    recv: &mut quinn::RecvStream,
    seq: u32,
) -> Snapshot3d {
    write_message(
        send,
        &ClientMessage::Input3d {
            generation: 1,
            seq,
            input: Default::default(),
        },
    )
    .await
    .unwrap();
    through_input(recv, seq).await
}

#[tokio::test]
async fn survival_recipe_login_and_private_profession_over_verified_quic() {
    tokio::time::timeout(Duration::from_secs(30), async {
        let root = case_root("login");
        let world = Arc::new(Mutex::new(
            VoxelWorld::open_or_create(&root.join("world.bin"), GameMode::Survival).unwrap(),
        ));
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, world.clone(), async {
            let _ = stopped.await;
        }));

        let mut alice = connect_session(&root, address, &cert).await;
        let alice_id = alice.model.player_id;
        let initial = alice.craft_view().unwrap().clone();
        assert_eq!(initial.progression, Progression::new(1).unwrap());
        assert_eq!(initial.request_id, 0);
        let inventory = alice.model.inventory.clone();

        let (_endpoint, bob) = connect_endpoint(address, cert).await.unwrap();
        let (mut send, mut recv) = bob.open_bi().await.unwrap();
        let bob_id = login(&mut send, &mut recv, "Bob").await;
        assert_ne!(bob_id, alice_id);
        verify_catalog(&mut recv, &alice).await;
        let first = through_input(&mut recv, 0).await;
        assert_eq!(first.survival.unwrap().craft.as_ref(), Some(&initial));

        // A later input on the same connection proves both forged requests were processed.
        for (player_id, generation, revision) in [
            (alice_id, 1, inventory.revision),
            (bob_id, 2, first.inventory.revision),
        ] {
            write_message(
                &mut send,
                &ClientMessage::Craft(CraftRequest {
                    player_id,
                    generation,
                    revision,
                    request_id: 77,
                    action: CraftAction::SelectProfession {
                        profession: Profession::Mechanic,
                    },
                }),
            )
            .await
            .unwrap();
        }
        let unchanged = barrier(&mut send, &mut recv, 1).await;
        assert_eq!(unchanged.survival.unwrap().craft.as_ref(), Some(&initial));
        assert_eq!(
            world.lock().await.craft_view(alice_id).as_ref(),
            Some(&initial)
        );
        alice.tick();
        let context = alice.craft_context().unwrap();
        assert_eq!(
            alice.select_profession(&context, Profession::Carpenter),
            Ok(1)
        );
        assert_eq!(alice.craft_pending(), Some(1));
        assert_eq!(alice.craft_view().unwrap(), &initial);
        while alice.craft_pending().is_some() {
            alice.tick();
            assert!(
                alice.connected(),
                "Session check failed at ack {}",
                alice.model.last_ack()
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let owner = alice.craft_view().unwrap();
        assert_eq!(owner.request_id, 1);
        assert_eq!(owner.result.as_ref().unwrap().status, CraftStatus::Success);
        assert_eq!(owner.progression.profession(), Some(Profession::Carpenter));
        assert_eq!(owner.progression.experience(Skill::Carpentry), 10);
        assert_eq!(owner.progression.experience(Skill::Mechanics), 0);
        assert_eq!(alice.model.inventory, inventory);
        let other = barrier(&mut send, &mut recv, 2).await;
        assert!(other.actors.iter().any(|a| a.id == alice_id));
        assert_eq!(other.survival.unwrap().craft.as_ref(), Some(&initial));
        assert_eq!(other.inventory, first.inventory);
        alice.disconnect();
        write_message(&mut send, &ClientMessage::Logout)
            .await
            .unwrap();
        while world.lock().await.player_count() != 0 || alice.shutdown_pending() {
            alice.tick();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        stop.send(()).unwrap();
        server.await.unwrap().unwrap();
    })
    .await
    .expect("crafting QUIC timeout");
}
