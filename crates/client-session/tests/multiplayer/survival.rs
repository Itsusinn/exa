//! Private needs, shared shelter and predicted movement while injured.
use super::*;

#[tokio::test]
async fn survival_needs_are_private_ordered_and_bound_to_quic_connection() {
    tokio::time::timeout(Duration::from_secs(25), async {
        let path = world_path("needs-quic");
        let manager = Arc::new(Mutex::new(
            VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap(),
        ));

        let (address, cert, server) = loopback::Server::start(manager.clone());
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
        chat(&mut s1, "Still here".into()).await;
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
        server.shutdown().await;
    })
    .await
    .expect("survival QUIC timeout");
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
        let path = world_path("thermal-quic");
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

        let (address, cert, server) = loopback::Server::start(manager.clone());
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
        server.shutdown().await;
    })
    .await
    .expect("shared shelter QUIC timeout");
}

#[tokio::test]
async fn leg_wound_prediction_replay_and_dressing_across_quic_reconnect() {
    tokio::time::timeout(Duration::from_secs(40), async {
        let path = world_path("injury-quic");
        let manager = Arc::new(Mutex::new(
            VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap(),
        ));

        let (address, cert, server) = loopback::Server::start(manager.clone());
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
        let mut model = exa_client_state::voxel::Client3d::default();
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
        chat(&mut s1, "/spawn".into()).await;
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
        server.shutdown().await;
    })
    .await
    .expect("injury QUIC timeout");
}
