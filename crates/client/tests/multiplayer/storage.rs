//! Stack and instance ownership across players, shared stores and reconnects.
use super::*;

#[tokio::test]
async fn survival_tools_keep_their_owner_independent_identity_over_quic() {
    tokio::time::timeout(Duration::from_secs(25), async {
        let path = world_path("chest-quic");
        let world = VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap();
        let position = generated_chest(&world);
        let manager = Arc::new(Mutex::new(world));

        let (address, cert, server) = loopback::Server::start(manager.clone());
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
        server.shutdown().await;
    })
    .await
    .expect("survival transfer timed out");
}

#[tokio::test]
async fn shared_chest_transfers_over_quic_reject_stale_requests_and_survive_reopen() {
    tokio::time::timeout(Duration::from_secs(20), async {
        let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
        let position = generated_chest(&*manager.lock().await);
        let (address, cert, server) = loopback::Server::start(manager.clone());
        let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
        let (mut s1, mut r1) = c1.open_bi().await.unwrap();
        login(&mut s1, &mut r1, "ChestAlice").await;
        snapshot(&mut r1, 0).await;
        // Supplies and the chest now follow natural safe ground.
        for seq in 1..=30 {
            sandbox_input(
                &mut s1,
                seq,
                PlayerInput {
                    pickup: true,
                    ..Default::default()
                },
            )
            .await;
            snapshot(&mut r1, seq).await;
        }
        let alice = snapshot(&mut r1, 30).await;
        assert_eq!(alice.inventory.len(), 1);
        // The second move reuses the stale revision and must leave the first move intact.
        for (from, to, stale) in [(0, 9, false), (9, 2, true)] {
            let command = InventoryCommand::Move {
                revision: 1,
                from,
                to,
                quantity: 1,
            };
            write_message(&mut s1, &ClientMessage::Inventory(0, command))
                .await
                .unwrap();
            loop {
                let s = snapshot(&mut r1, 30).await;
                if s.inventory.revision == 2 && (!stale || !s.container_error.is_empty()) {
                    assert!(s.inventory.slots[0].is_none());
                    assert!(s.inventory.slots[9].is_some());
                    assert!(s.inventory.slots[2].is_none());
                    break;
                }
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
        chat(
            &mut s2,
            format!("/tp {} {} {}", approach[0], approach[1], approach[2]),
        )
        .await;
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
        let path = world_path("chest-quic");
        manager.lock().await.save(&path).unwrap();
        c1.close(0u32.into(), b"test complete");
        c2.close(0u32.into(), b"test complete");
        server.shutdown().await;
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
async fn village_and_town_stock_has_one_winner_over_quic() {
    // Keep a fresh authority and an independent timeout for each container.
    for (position, destinations, item) in [
        (
            [945, 36, -1461],
            ["945.5 36 -1458.5", "946.5 36 -1459.5"],
            CROWBAR,
        ),
        (
            [926, 36, -1435],
            ["926.5 36 -1437.5", "927.5 36 -1437.5"],
            BANDAGE,
        ),
        (
            [926, 36, -1457],
            ["926.5 36 -1458.5", "927.5 36 -1458.5"],
            RATION,
        ),
        (
            [923, 36, -1435],
            ["925.5 36 -1435.5", "925.5 36 -1436.5"],
            BANDAGE,
        ),
        (
            [923, 36, -1457],
            ["925.5 36 -1457.5", "925.5 36 -1458.5"],
            RATION,
        ),
        (
            [-256, 29, -77],
            ["-253.5 29 -76.5", "-254.5 29 -75.5"],
            CROWBAR,
        ),
        (
            [-256, 29, -74],
            ["-253.5 29 -73.5", "-254.5 29 -74.5"],
            RATION,
        ),
    ] {
        eprintln!("Racing for {item} at {position:?}");
        race_structure_stock(position, destinations, item).await;
    }
}

async fn race_structure_stock(position: [i32; 3], destinations: [&str; 2], expected: &str) {
    tokio::time::timeout(Duration::from_secs(20), async {
        let manager = Arc::new(Mutex::new(VoxelWorld::new(12345).unwrap()));
        let (address, cert, server) = loopback::Server::start(manager);
        let mut peers = Vec::new();
        let mut initial = None;
        for (name, destination) in ["Alice", "Bob"].into_iter().zip(destinations) {
            let (endpoint, connection) = connect_endpoint(address, cert.clone()).await.unwrap();
            let (mut tx, mut rx) = connection.open_bi().await.unwrap();
            login(&mut tx, &mut rx, name).await;
            chat(&mut tx, format!("/tp {destination}")).await;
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
        server.shutdown().await;
    })
    .await
    .expect("structure loot race timed out");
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

        let (address, cert, server) = loopback::Server::start(Arc::new(Mutex::new(world)));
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
        server.shutdown().await;
    })
    .await
    .expect("utility subscription timed out");
}
