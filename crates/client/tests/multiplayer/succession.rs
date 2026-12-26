//! Partial remains, succession and ownership after restarting the authority.
use super::*;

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

            let (address, cert, server) = loopback::Server::start(Arc::new(Mutex::new(world)));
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
            server.shutdown().await;
        }
    })
    .await
    .expect("survival death and restart timed out");
}
