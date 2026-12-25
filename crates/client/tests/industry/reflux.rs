//! Preserve the completed planning loop and verify only the four requested additions.
use super::*;
use std::fs;

fn directory() -> std::path::PathBuf {
    circuit::directory("EXA_REFLUX_RUN", "reflux")
}

#[test]
#[ignore = "Create an isolated planning loop for native controls"]
fn prepare() {
    let dir = directory();
    let live = checkpoint::seed(&dir, seed_world);

    eprintln!("Reflux fixture devices {}", live.terrain.equipment.len());
    fs::File::create_new(dir.join("ready")).unwrap();
}

#[test]
#[ignore = "Audit the saved planning loop after native shutdown and restart"]
fn stopped() {
    let dir = directory();
    let (_locks, before, after) = checkpoint::stopped(&dir, false);
    let a = &before.terrain.equipment;
    let b = &after.terrain.equipment;
    assert_eq!(a.len() + 4, b.len());
    assert_eq!(before.industry_ledger(), after.industry_ledger());
    for (id, old) in a {
        assert_eq!(&b[id], old);
    }
    let added = [
        (32, EquipmentKind::RefluxColumn),
        (38, EquipmentKind::Condenser),
        (44, EquipmentKind::Reboiler),
        (50, EquipmentKind::Tee),
    ]
    .map(|(z, kind)| {
        let d = b.values().find(|d| d.origin == [40, 81, z]).unwrap();
        assert!(!a.contains_key(&d.id) && d.kind == kind && d.revision > 0);
        assert_eq!(d.axis, if kind == EquipmentKind::Tee { 11 } else { 0 });
        assert!(
            d.contents.is_empty()
                && d.internal_energy_j == 0.
                && !d.unit_enabled
                && d.reading.is_none()
        );
        assert_eq!(
            d.column_design,
            kind.is_column().then(ColumnDesign::default)
        );
        d
    });
    let [tower, condenser, reboiler, tee] = added;
    circuit::revisions(&dir, [tower.revision, reboiler.revision, tee.revision]);
    assert!(
        tower.revision < condenser.revision
            && condenser.revision < reboiler.revision
            && reboiler.revision < tee.revision
    );
    eprintln!(
        "Planning loop unchanged, new device IDs {:?}",
        added.map(|d| d.id)
    );
}

#[path = "../../../server/tests/support/reflux_fixture.rs"]
mod reflux_fixture;
fn seed_world(path: &std::path::Path) -> VoxelWorld {
    let mut world = VoxelWorld::new(12345).unwrap();
    for x in (-32..64).step_by(16) {
        for z in (-32..64).step_by(16) {
            for y in (0..WORLD_HEIGHT).step_by(16) {
                if !world.terrain.blocks.contains_key(&[x, y, z]) {
                    assert!(world.terrain.apply_chunk([x, y, z], &vec![AIR; 4096]));
                }
            }
        }
    }
    for x in -32..64 {
        for z in -32..64 {
            world.terrain.set([x, 80, z], STONE);
            for y in 81..110 {
                world.terrain.set([x, y, z], AIR);
            }
        }
    }
    let devices = reflux_fixture::fixture([0, 81, 16]);
    // Support raised vessels without filling any occupied pipe or equipment cells.
    let occupied: std::collections::BTreeSet<_> = devices
        .values()
        .flat_map(exa_simulation::equipment::occupied_cells)
        .collect();
    for device in devices
        .values()
        .filter(|d| matches!(d.kind, EquipmentKind::Vessel | EquipmentKind::Condenser))
    {
        for x in device.origin[0]..device.origin[0] + device.size()[0] {
            for z in device.origin[2]..device.origin[2] + device.size()[2] {
                let p = [x, device.origin[1] - 1, z];
                if !occupied.contains(&p) {
                    world.terrain.set(p, STONE);
                }
            }
        }
    }
    world.save(path).unwrap();
    // Seed only this fresh, isolated test archive through its public validated format.
    let archive_path = std::fs::read_dir(path.with_extension("industry"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let old = exa_server::industry_data::read(&archive_path).unwrap();
    world.terrain.equipment.replace(devices);
    let archive = exa_server::industry_data::IndustryArchive::capture(
        &world.terrain,
        old.seed,
        old.last_update,
        old.generation,
        1,
        1000,
        old.ledger,
    )
    .unwrap();
    std::fs::remove_file(&archive_path).unwrap();
    exa_server::industry_data::write_new(&archive_path, &archive).unwrap();
    VoxelWorld::load(path).unwrap()
}

#[tokio::test]
async fn reflux_equipment_and_complete_loop() {
    tokio::time::timeout(Duration::from_secs(120), async {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/column-loop-quic")
            .join(uuid::Uuid::new_v4().to_string())
            .join("world3d.bin");
        let world = seed_world(&path);
        let manager = Arc::new(Mutex::new(world));
        let (address, cert, server) = loopback::Server::start(manager.clone());
        let mut a = Peer::connect(address, cert.clone(), 111).await;
        let mut b = Peer::connect(address, cert, 112).await;
        a.teleport([1.5, 81.0, 13.5]).await;
        b.teleport([2.5, 81.0, 13.5]).await;
        let report = a.inspect(1, 1).await;
        assert_eq!(report.status, AssemblyStatus::Complete, "{report:?}");
        assert_eq!(report.lines.len(), 9);
        assert!(b.model.lock().await.assembly_reply.is_none());
        assert_eq!(b.inspect(1, 1).await.status, AssemblyStatus::Complete);
        a.kit(REFLUX_COLUMN_ITEM).await;
        b.kit(REFLUX_COLUMN_ITEM).await;
        for (kind, z) in [
            (EquipmentKind::RefluxColumn, 0),
            (EquipmentKind::Condenser, 6),
            (EquipmentKind::Reboiler, 12),
            (EquipmentKind::Tee, 18),
        ] {
            a.teleport([40.5, 81.0, z as f32 - 2.5]).await;
            b.teleport([41.5, 81.0, z as f32 - 2.5]).await;
            let before = a.quantity(kind.item_id()).await + b.quantity(kind.item_id()).await;
            let design = kind.is_column().then(ColumnDesign::default);
            let ma = a.place_command(kind, [40, 81, z], design.clone()).await;
            let mb = b.place_command(kind, [40, 81, z], design).await;
            tokio::join!(a.send(ma.clone()), b.send(mb));
            a.wait(|m| {
                m.terrain
                    .equipment
                    .values()
                    .any(|d| d.origin == [40, 81, z] && d.kind == kind)
            })
            .await;
            b.wait(|m| {
                m.terrain
                    .equipment
                    .values()
                    .any(|d| d.origin == [40, 81, z] && d.kind == kind)
            })
            .await;
            a.wait(|m| m.inventory.revision > 0).await;
            tokio::time::sleep(Duration::from_millis(150)).await;
            assert_eq!(
                a.quantity(kind.item_id()).await + b.quantity(kind.item_id()).await,
                before - 1
            );
            a.send(ma).await;
            tokio::time::sleep(Duration::from_millis(150)).await;
            assert_eq!(
                a.quantity(kind.item_id()).await + b.quantity(kind.item_id()).await,
                before - 1
            );
        }
        a.teleport([1.5, 81.0, 13.5]).await;
        b.teleport([2.5, 81.0, 13.5]).await;
        assert_eq!(a.inspect(1, 2).await.status, AssemblyStatus::Complete);
        assert_eq!(b.inspect(1, 2).await.status, AssemblyStatus::Complete);
        let before: Vec<_> = manager
            .lock()
            .await
            .terrain
            .equipment
            .values()
            .map(facts)
            .collect();
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(
            manager
                .lock()
                .await
                .terrain
                .equipment
                .values()
                .map(facts)
                .collect::<Vec<_>>(),
            before
        );
        let restored = {
            let w = manager.lock().await;
            w.save(&path).unwrap();
            let restored = VoxelWorld::load(&path).unwrap();
            assert_eq!(
                restored
                    .terrain
                    .equipment
                    .values()
                    .map(facts)
                    .collect::<Vec<_>>(),
                before
            );
            assert_eq!(restored.industry_ledger(), w.industry_ledger());
            restored
        };
        // A real authoritative removal invalidates both players' cached reports.
        a.teleport([40.5, 81.0, 15.5]).await;
        let m = a.model.lock().await;
        let d = m
            .terrain
            .equipment
            .values()
            .find(|d| d.origin == [40, 81, 18])
            .unwrap();
        let id = d.id;
        let (yaw, pitch) = aim(m.body.position, [40.5, 81.5, 18.5]);
        let remove = EquipmentCommand::Remove {
            id,
            revision: d.revision,
            yaw,
            pitch,
            inventory_revision: m.inventory.revision,
        };
        drop(m);
        a.send(ClientMessage::Equipment(0, remove)).await;
        a.wait(|m| !m.terrain.equipment.contains_key(&id)).await;
        b.wait(|m| {
            m.assembly_reply
                .as_ref()
                .is_some_and(|r| r.status == AssemblyStatus::Stale)
        })
        .await;
        drop(a);
        drop(b);
        server.shutdown().await;

        let (address, cert, server) = loopback::Server::start(Arc::new(Mutex::new(restored)));
        let mut reopened = Peer::connect(address, cert, 111).await;
        reopened.teleport([1.5, 81.0, 13.5]).await;
        assert_eq!(
            reopened.inspect(1, 1).await.status,
            AssemblyStatus::Complete
        );
        drop(reopened);
        server.shutdown().await;
    })
    .await
    .expect("reflux equipment scenario timed out");
}
