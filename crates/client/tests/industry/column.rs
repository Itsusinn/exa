//! Check construction, report invalidation and the saved column design.
use super::*;
use std::fs;

fn directory() -> std::path::PathBuf {
    circuit::directory("EXA_COLUMN_RUN", "column")
}

#[tokio::test]
#[ignore = "Prepare fresh native column checkpoints using two real QUIC peers"]
async fn prepare() {
    let dir = directory();
    fs::create_dir(&dir).unwrap();
    column_scenario(Some(&dir)).await;
    fs::File::create_new(dir.join("ready")).unwrap();
}

#[test]
#[ignore = "Read the isolated column archive after native restart"]
fn stopped() {
    let dir = directory();
    let (_locks, source, live) = checkpoint::stopped(&dir, false);
    let a = &source.terrain.equipment;
    let b = &live.terrain.equipment;
    assert_eq!(a.len(), 11);
    assert_eq!(b.len(), 12);
    assert_eq!(source.industry_ledger(), live.industry_ledger());
    for (id, old) in a {
        assert_eq!(&b[id], old);
    }
    let feed = a.values().find(|v| v.origin == [-5, 84, 16]).unwrap();
    assert_eq!(feed.kind, EquipmentKind::Vessel);
    assert_eq!(feed.contents.len(), 2);
    assert!(feed.contents.iter().all(|c| c.moles == 20.));
    let master = a.values().find(|v| v.origin == [0, 81, 16]).unwrap();
    assert_eq!(master.size(), [2, 6, 2]);
    let built = b.values().find(|v| v.origin == [12, 81, 16]).unwrap();
    assert_eq!(built.kind, EquipmentKind::Column);
    assert!(!a.contains_key(&built.id) && built.revision > master.revision && built.is_empty());
    assert_eq!(
        built.column_design,
        Some(ColumnDesign {
            diameter: 3,
            ..Default::default()
        })
    );
    assert_eq!(built.size(), [3, 8, 3]);
    circuit::revisions(&dir, [master.revision, feed.revision, built.revision]);
    eprintln!(
        "Column {} restored, existing tower and 40 mol of charged feed unchanged",
        built.id
    );
}

impl Peer {
    async fn build(&mut self, kind: EquipmentKind, origin: [i32; 3]) -> u64 {
        self.teleport([origin[0] as f32 + 0.5, origin[1] as f32, 13.5])
            .await;
        let message = self.place_command(kind, origin, None).await;
        self.send(message).await;
        self.wait(|m| m.terrain.equipment.values().any(|e| e.origin == origin))
            .await;
        self.model
            .lock()
            .await
            .terrain
            .equipment
            .values()
            .find(|e| e.origin == origin)
            .unwrap()
            .id
    }
}
#[tokio::test]
async fn column_construction_and_external_connections() {
    column_scenario(None).await;
}

async fn column_scenario(native: Option<&std::path::Path>) {
    tokio::time::timeout(Duration::from_secs(100), async {
        let mut world = VoxelWorld::new(12345).unwrap();
        for x in [-16, 0, 16] {
            for z in [0, 16, 32] {
                for y in (0..WORLD_HEIGHT).step_by(16) {
                    if !world.terrain.blocks.contains_key(&[x, y, z]) {
                        assert!(world.terrain.apply_chunk([x, y, z], &vec![AIR; 4096]));
                    }
                }
            }
        }
        for x in -10..28 {
            for z in 10..39 {
                world.terrain.set([x, 80, z], STONE);
                for y in 81..110 {
                    world.terrain.set([x, y, z], AIR);
                }
            }
        }
        for (range, y) in [(-5..0, 83), (2..6, 85)] {
            for x in range {
                world.terrain.set([x, y, 16], STONE);
            }
        }
        let manager = Arc::new(Mutex::new(world));
        let (address, cert, server) = loopback::Server::start(manager.clone());
        let mut a = Peer::connect(address, cert.clone(), 101).await;
        let mut b = Peer::connect(address, cert, 102).await;
        a.teleport([0.5, 81.0, 13.5]).await;
        b.teleport([1.5, 81.0, 13.5]).await;
        a.kit(COLUMN_ITEM).await;
        a.kit(COLUMN_ITEM).await;
        b.kit(COLUMN_ITEM).await;
        let design = ColumnDesign {
            spec: DistillationSpec {
                trays: 4,
                feed_tray: 2,
                ..Default::default()
            },
            ..Default::default()
        };
        let before = a.quantity(COLUMN_ITEM).await;
        let bad = a
            .place_command(EquipmentKind::Column, [0, 81, 16], None)
            .await;
        a.send(bad).await;
        a.wait(|m| !m.container_error.is_empty()).await;
        assert_eq!(a.quantity(COLUMN_ITEM).await, before);
        assert!(manager.lock().await.terrain.equipment.is_empty());
        let second_before = b.quantity(COLUMN_ITEM).await;
        let ma = a
            .place_command(EquipmentKind::Column, [0, 81, 16], Some(design.clone()))
            .await;
        let mb = b
            .place_command(EquipmentKind::Column, [0, 81, 16], Some(design.clone()))
            .await;
        tokio::join!(a.send(ma.clone()), b.send(mb));
        a.wait(|m| {
            m.terrain
                .equipment
                .values()
                .any(|e| e.kind == EquipmentKind::Column)
        })
        .await;
        b.wait(|m| {
            m.terrain
                .equipment
                .values()
                .any(|e| e.kind == EquipmentKind::Column)
        })
        .await;
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(
            a.quantity(COLUMN_ITEM).await + b.quantity(COLUMN_ITEM).await,
            before + second_before - 1
        );
        a.send(ma).await; // A duplicate cannot place or charge a second time.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            a.quantity(COLUMN_ITEM).await + b.quantity(COLUMN_ITEM).await,
            before + second_before - 1
        );
        let column = a
            .model
            .lock()
            .await
            .terrain
            .equipment
            .values()
            .find(|e| e.kind == EquipmentKind::Column)
            .unwrap()
            .clone();
        assert_eq!(column.column_design, Some(design.clone()));
        assert_eq!(column.size(), [2, 6, 2]);
        assert_eq!(
            facts(&b.model.lock().await.terrain.equipment[&column.id]),
            facts(&column)
        );
        tokio::time::sleep(Duration::from_millis(550)).await;
        a.chat("/fly on").await;
        a.wait(|m| m.flying).await;
        let mut feed = 0;
        let mut breakable = 0;
        for (kind, p) in [
            (EquipmentKind::Vessel, [-5, 84, 16]),
            (EquipmentKind::Pump, [-3, 84, 16]),
            (EquipmentKind::Valve, [-2, 84, 16]),
            (EquipmentKind::Pipe, [-1, 84, 16]),
            (EquipmentKind::Valve, [2, 86, 16]),
            (EquipmentKind::Pipe, [3, 86, 16]),
            (EquipmentKind::Vessel, [4, 86, 16]),
            (EquipmentKind::Valve, [2, 81, 16]),
            (EquipmentKind::Pipe, [3, 81, 16]),
            (EquipmentKind::Vessel, [4, 81, 16]),
        ] {
            let id = a.build(kind, p).await;
            if p == [-5, 84, 16] {
                feed = id;
            }
            if p == [-1, 84, 16] {
                breakable = id;
            }
        }
        a.teleport([0.5, 81.0, 13.5]).await;
        let report = a.inspect(column.id, 1).await;
        assert_eq!(report.master_kind, EquipmentKind::Column);
        assert_eq!(report.status, AssemblyStatus::Complete, "{report:?}");
        assert_eq!(report.lines.len(), 3);
        assert!(
            b.model.lock().await.assembly_reply.is_none(),
            "reports remain private"
        );
        let other = b.inspect(column.id, 1).await;
        assert_eq!(report, other);
        a.teleport([-4.5, 84.0, 13.5]).await;
        let (yaw, pitch) = aim(a.model.lock().await.body.position, [-4.0, 85.4, 17.0]);
        a.send(ClientMessage::Input3d {
            generation: 0,
            seq: 1,
            input: PlayerInput {
                yaw,
                pitch,
                ..Default::default()
            },
        })
        .await;
        tokio::time::sleep(Duration::from_millis(550)).await;
        a.chat(&format!("/industry charge {feed} 20 20 330")).await;
        a.wait(|m| !m.terrain.equipment[&feed].contents.is_empty())
            .await;
        let before_facts = manager
            .lock()
            .await
            .terrain
            .equipment
            .iter()
            .map(|(id, d)| (*id, facts(d)))
            .collect::<Vec<_>>();
        let before_ledger = manager.lock().await.industry_ledger().clone();
        tokio::time::sleep(Duration::from_millis(650)).await;
        assert_eq!(
            manager
                .lock()
                .await
                .terrain
                .equipment
                .iter()
                .map(|(id, d)| (*id, facts(d)))
                .collect::<Vec<_>>(),
            before_facts
        );
        assert_eq!(manager.lock().await.industry_ledger(), &before_ledger);
        a.teleport([0.5, 81.0, 13.5]).await;
        let restored =
            checkpoint::round_trip(&*manager.lock().await, native, checkpoint::Scenario::Single);

        a.teleport([-0.5, 84.0, 13.5]).await;
        let m = a.model.lock().await;
        let d = &m.terrain.equipment[&breakable];
        let (yaw, pitch) = aim(m.body.position, d.origin.map(|n| n as f32 + 0.5));
        let remove = EquipmentCommand::Remove {
            id: d.id,
            revision: d.revision,
            yaw,
            pitch,
            inventory_revision: m.inventory.revision,
        };
        drop(m);
        a.send(ClientMessage::Equipment(0, remove)).await;
        a.wait(|m| !m.terrain.equipment.contains_key(&breakable))
            .await;
        b.wait(|m| {
            m.assembly_reply
                .as_ref()
                .is_some_and(|r| r.status == AssemblyStatus::Stale)
        })
        .await;
        a.teleport([0.5, 81.0, 13.5]).await;
        assert_eq!(
            a.inspect(column.id, 2).await.status,
            AssemblyStatus::Incomplete
        );
        drop(a);
        drop(b);
        server.shutdown().await;

        let (address, cert, server) = loopback::Server::start(Arc::new(Mutex::new(restored)));
        let reopened = Peer::connect(address, cert, 101).await;
        reopened
            .wait(|m| m.terrain.equipment.contains_key(&column.id))
            .await;
        assert_eq!(
            reopened.model.lock().await.terrain.equipment[&column.id].column_design,
            Some(design)
        );
        assert!(reopened.model.lock().await.assembly_reply.is_none());
        drop(reopened);
        server.shutdown().await;
    })
    .await
    .expect("column construction scenario timed out");
}
