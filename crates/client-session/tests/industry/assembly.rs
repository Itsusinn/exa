//! Verify native pump reversal and tank placement against a stopped baseline.
use super::{
    checkpoint::{self, facts},
    circuit,
    equipment::item_count,
    geometry::construction_pad,
    peer::{reopen, start_pair},
};
use exa_protocol::*;
use std::{fs, time::Duration};

fn directory() -> std::path::PathBuf {
    circuit::directory("EXA_ASSEMBLY_RUN", "assembly")
}

#[tokio::test]
#[ignore = "Prepare two fresh exchanger checkpoints and separate operator identities"]
async fn prepare() {
    let dir = directory();
    fs::create_dir(&dir).unwrap();
    scenario(Some(&dir)).await;
    checkpoint::operators(&dir);
}

#[test]
#[ignore = "Audit the restored four-tank report and the single new tank"]
fn stopped() {
    let dir = directory();
    let (_locks, source, live) = checkpoint::stopped(&dir, true);
    assert_eq!(source.industry_ledger(), live.industry_ledger());
    let a = &source.terrain.equipment;
    let b = &live.terrain.equipment;
    assert_eq!(a.len(), 14);
    assert_eq!(b.len(), 15);
    for (id, old) in a {
        let mut expected = old.clone();
        if old.origin == [-3, 81, 16] {
            assert_eq!(old.kind, EquipmentKind::Pump);
            assert!(!old.pump_reversed && b[id].revision > old.revision + 1);
            expected.revision = b[id].revision;
        }
        assert_eq!(&expected, &b[id]);
    }
    let lookup = |origin| b.values().find(|d| d.origin == origin).unwrap();
    let hx = lookup([0, 81, 16]);
    let pump = lookup([-3, 81, 16]);
    let tank = lookup([8, 81, 27]);
    assert!(!a.contains_key(&tank.id) && tank.kind == EquipmentKind::Tank && tank.is_empty());
    assert_eq!(
        tank.tank_size,
        Some(TankSize {
            diameter: 4,
            height: 6
        })
    );
    assert_eq!(tank.size(), [4, 6, 4]);
    let report = exa_server::assembly::inspect(b, hx.id, 1);
    assert_eq!(report.status, AssemblyStatus::Complete);
    assert_eq!(report.lines[0].pump_id, Some(pump.id));
    circuit::revisions(&dir, [hx.revision, pump.revision, tank.revision]);
    eprintln!(
        "Restored inlet pump revision {}, new tank {}, four complete connections",
        pump.revision, tank.id
    );
}

pub(super) async fn scenario(native: Option<&std::path::Path>) {
    tokio::time::timeout(Duration::from_secs(120), async {
        let world = construction_pad(-10..28, 10..39, 100);
        let (manager, server, mut first, mut second) = start_pair(world, [97, 98]).await;
        first.teleport([0.5, 81.0, 13.5]).await;
        second.teleport([16.5, 81.0, 24.5]).await;
        for count in 1..=3 {
            tokio::time::sleep(Duration::from_millis(550)).await;
            first.chat("/industry kit").await;
            first
                .wait(|m| item_count(&m.inventory, TANK_ITEM) >= count * 2)
                .await;
        }
        second.chat("/industry kit").await;
        second
            .wait(|m| m.inventory.iter().any(|i| i.item_id == TANK_ITEM))
            .await;
        let mut ids = std::collections::BTreeMap::new();
        for z in [16, 18] {
            let stand_z = if z == 16 { 13.5 } else { 21.5 };
            for (x, kind) in [
                (-5, EquipmentKind::Tank),
                (-3, EquipmentKind::Pump),
                (-2, EquipmentKind::Valve),
                (-1, EquipmentKind::Pipe),
                (2, EquipmentKind::Pipe),
                (3, EquipmentKind::Tank),
            ] {
                first.teleport([x as f32 + 0.5, 81.0, stand_z]).await;
                first.place(kind, 0, [x, 80, z]).await;
                ids.insert((x, z), first.placed_id([x, 81, z]).await);
            }
        }
        first.teleport([0.5, 81.0, 13.5]).await;
        first
            .place(EquipmentKind::HeatExchanger, 0, [0, 80, 16])
            .await;
        first.wait_for_devices(13).await;
        second.wait_for_devices(13).await;
        let hx = first.device_of_kind(EquipmentKind::HeatExchanger).await.id;

        // Invalid dimensions are rejected before any part of the build or inventory commits.
        first.teleport([8.5, 81.0, 13.5]).await;
        first.select_equipment(TANK_ITEM).await;
        let before = first.model.lock().await.inventory.clone();
        first.model.lock().await.container_error.clear();
        first
            .place_sized(
                EquipmentKind::Tank,
                0,
                [8, 80, 16],
                Some(TankSize {
                    diameter: 7,
                    height: 6,
                }),
            )
            .await;
        first.wait(|m| !m.container_error.is_empty()).await;
        assert_eq!(first.model.lock().await.inventory, before);
        assert_eq!(manager.lock().await.terrain.equipment.len(), 13);

        // Both peers propose the same footprint. Only one full-size instance and one item are committed.
        second.teleport([10.5, 81.0, 13.5]).await;
        second.select_equipment(TANK_ITEM).await;
        first.model.lock().await.container_error.clear();
        second.model.lock().await.container_error.clear();
        let size = TankSize {
            diameter: 4,
            height: 6,
        };
        let second_before = second.model.lock().await.inventory.clone();
        tokio::join!(
            first.place_sized(EquipmentKind::Tank, 0, [8, 80, 16], Some(size)),
            second.place_sized(EquipmentKind::Tank, 0, [8, 80, 16], Some(size)),
        );
        first
            .wait(|m| {
                m.terrain.equipment.len() == 14
                    && (m.inventory.revision > before.revision || !m.container_error.is_empty())
            })
            .await;
        second
            .wait(|m| {
                m.terrain.equipment.len() == 14
                    && (m.inventory.revision > second_before.revision
                        || !m.container_error.is_empty())
            })
            .await;
        let tanks = |bag: &PlayerInventory| item_count(bag, TANK_ITEM);
        let first_after = first.model.lock().await.inventory.clone();
        let second_after = second.model.lock().await.inventory.clone();
        assert_eq!(
            tanks(&before) + tanks(&second_before),
            tanks(&first_after) + tanks(&second_after) + 1
        );
        assert!((first_after == before) ^ (second_after == second_before));
        let large = first
            .model
            .lock()
            .await
            .terrain
            .equipment
            .values()
            .find(|d| d.origin == [8, 81, 16])
            .unwrap()
            .clone();
        assert_eq!(large.tank_size, Some(size));
        assert_eq!(large.size(), [4, 6, 4]);
        assert_eq!(
            facts(&second.model.lock().await.terrain.equipment[&large.id]),
            facts(&large)
        );

        first.teleport([0.5, 81.0, 13.5]).await;
        second.teleport([1.5, 81.0, 13.5]).await;
        let report = first.check_assembly(hx, 1).await;
        let other = second.check_assembly(hx, 1).await;
        assert_eq!(report.status, AssemblyStatus::Complete);
        assert_eq!(report, other);
        assert_eq!(
            report,
            exa_server::assembly::inspect(&manager.lock().await.terrain.equipment, hx, 1)
        );

        let restored = checkpoint::round_trip(
            &*manager.lock().await,
            native,
            checkpoint::Scenario::Assembly,
        );
        assert_eq!(
            exa_server::assembly::inspect(&restored.terrain.equipment, hx, 1).status,
            AssemblyStatus::Complete
        );

        // A physical edit invalidates both subscribers; a fresh request diagnoses the missing line.
        first.teleport([-1.5, 81.0, 13.5]).await;
        let valve = first.device(ids[&(-2, 16)]).await;
        let (yaw, pitch) = first.point_at(&valve).await;
        let inventory_revision = first.model.lock().await.inventory.revision;
        first
            .send(ClientMessage::Equipment(
                0,
                EquipmentCommand::Remove {
                    id: valve.id,
                    revision: valve.revision,
                    yaw,
                    pitch,
                    inventory_revision,
                },
            ))
            .await;
        first
            .wait(|m| {
                !m.terrain.equipment.contains_key(&valve.id)
                    && m.assembly_reply
                        .as_ref()
                        .is_some_and(|r| r.status == AssemblyStatus::Stale)
            })
            .await;
        second
            .wait(|m| {
                m.assembly_reply
                    .as_ref()
                    .is_some_and(|r| r.status == AssemblyStatus::Stale)
            })
            .await;
        first.teleport([0.5, 81.0, 13.5]).await;
        let broken = first.check_assembly(hx, 2).await;
        assert_eq!(broken.status, AssemblyStatus::Incomplete);
        assert!(!broken.lines[0].valid);
        drop(first);
        drop(second);
        server.shutdown().await;

        // Restore into a new authority and read the same specification over a new QUIC session.
        let (server, reopened) = reopen(restored, 97).await;
        reopened
            .wait(|m| m.terrain.equipment.contains_key(&large.id))
            .await;
        assert_eq!(
            facts(&reopened.model.lock().await.terrain.equipment[&large.id]),
            facts(&large)
        );
        assert!(reopened.model.lock().await.assembly_reply.is_none());
        drop(reopened);
        server.shutdown().await;
    })
    .await
    .expect("industrial parameterized build and assembly scenario timed out");
}
