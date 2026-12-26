//! Verify two operators controlling a running water circuit against a stopped baseline.
use super::{checkpoint, circuit, geometry::construction_pad, peer::start_pair};
use exa_protocol::*;
use exa_server::voxel::VoxelWorld;
use std::{fs, time::Duration};

fn directory() -> std::path::PathBuf {
    circuit::directory("EXA_VALVE_RUN", "valve")
}

#[tokio::test]
#[ignore = "Prepare two fresh hydraulic checkpoints and separate operator identities"]
async fn prepare() {
    let dir = directory();
    fs::create_dir(&dir).unwrap();
    scenario(Some(&dir)).await;
    checkpoint::operators(&dir);
}

#[test]
#[ignore = "Audit control changes, net transfer and energy after reconnection"]
fn stopped() {
    let dir = directory();
    let (_locks, source, live) = checkpoint::stopped(&dir, true);
    use exa_server::process::{stored_energy_j, water_moles};
    let a = &source.terrain.equipment;
    let b = &live.terrain.equipment;
    assert_eq!((a.len(), b.len()), (6, 6));
    for (id, old) in a {
        let new = &b[id];
        let mut expected = old.clone();
        assert!(new.revision >= old.revision);
        expected.revision = new.revision;
        match old.kind {
            EquipmentKind::Pump => {
                assert!(!old.enabled && !old.pump_reversed && new.revision >= old.revision + 3);
                expected.pump_reversed = true;
            }
            EquipmentKind::Valve => {
                assert_eq!(old.opening, 0.5);
                assert!(new.revision >= old.revision + 2);
                expected.opening = 0.25;
            }
            EquipmentKind::Tank => {
                let delta = water_moles(new) - water_moles(old);
                assert!(if old.origin[0] < 0 {
                    delta < 0.
                } else {
                    delta > 0.
                });
                expected.contents.clone_from(&new.contents);
                expected.internal_energy_j = new.internal_energy_j;
            }
            EquipmentKind::Pipe => {}
            _ => panic!("Unexpected equipment in water circuit"),
        }
        assert_eq!(new, &expected);
    }
    let at = |x| b.values().find(|v| v.origin == [x, 81, 16]).unwrap();
    circuit::revisions(&dir, [-1, 0, 2].map(|x| at(x).revision));
    let totals = |world: &VoxelWorld| {
        let devices = world.terrain.equipment.values();
        let moles = devices.clone().map(water_moles).sum::<f64>();
        assert!((moles - 7000. / 0.01801528).abs() < 1e-5);
        devices.map(stored_energy_j).sum::<f64>()
    };
    let mut ledger = source.industry_ledger().clone();
    let work = live.industry_ledger().pump_work_j - ledger.pump_work_j;
    ledger.pump_work_j = live.industry_ledger().pump_work_j;
    assert_eq!(live.industry_ledger(), &ledger);
    let residual = totals(&live) - totals(&source) - work;
    assert!(work > 0. && residual.abs() < 0.1);
    let right = at(2);
    let liters = (water_moles(right) - water_moles(&a[&right.id])) * 0.01801528;
    eprintln!("Transferred {liters} L, retained 7000 L, work {work} J, residual {residual} J");
}

pub(super) async fn scenario(native: Option<&std::path::Path>) {
    tokio::time::timeout(Duration::from_secs(90), async {
        let world = construction_pad(-10..10, 10..26, 92);
        let (manager, server, mut first, mut second) = start_pair(world, [91, 92]).await;
        first.teleport([-3.0, 81.0, 19.5]).await;
        second.teleport([-3.0, 81.0, 22.5]).await;
        first.kit(PUMP_ITEM).await;
        let mut ids = Vec::new();
        for (x, kind) in [
            (-4, EquipmentKind::Tank),
            (-2, EquipmentKind::Pipe),
            (-1, EquipmentKind::Pump),
            (0, EquipmentKind::Valve),
            (1, EquipmentKind::Pipe),
            (2, EquipmentKind::Tank),
        ] {
            first.teleport([x as f32 + 0.5, 81.0, 19.5]).await;
            first.place(kind, 0, [x, 80, 16]).await;
            let count = ids.len() + 1;
            first.wait_for_devices(count).await;
            ids.push(first.placed_id([x, 81, 16]).await);
        }
        second.wait_for_devices(6).await;
        let (left, pump, valve, right) = (ids[0], ids[2], ids[3], ids[5]);
        for (id, x, liters) in [(left, -3.0, 3000), (right, 3.0, 4000)] {
            first.teleport([x, 81.0, 19.5]).await;
            first.fill_tank(id, liters, 293.15).await;
        }
        let initial_moles: f64 = manager
            .lock()
            .await
            .terrain
            .equipment
            .values()
            .flat_map(|e| &e.contents)
            .map(|c| c.moles)
            .sum();
        let initial_energy: f64 = manager
            .lock()
            .await
            .terrain
            .equipment
            .values()
            .map(exa_server::process::stored_energy_j)
            .sum();
        first.teleport([-0.5, 81.0, 19.5]).await;
        first.configure(pump, true, 1.0, false).await;
        let start_right = manager.lock().await.terrain.equipment[&right].contents[0].moles;
        first
            .wait(|m| m.terrain.equipment[&right].contents[0].moles > start_right + 1.0)
            .await;
        second
            .wait(|m| m.terrain.equipment[&right].contents[0].moles > start_right + 1.0)
            .await;
        // Physics facts can update without making a player's control revision stale.
        let pump_revision = first.model.lock().await.terrain.equipment[&pump].revision;
        tokio::time::sleep(Duration::from_millis(450)).await;
        assert_eq!(
            first.model.lock().await.terrain.equipment[&pump].revision,
            pump_revision
        );
        first.configure(valve, false, 0.0, false).await;
        tokio::time::sleep(Duration::from_millis(350)).await;
        let stopped_moles = manager.lock().await.terrain.equipment[&right].contents[0].moles;
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(
            manager.lock().await.terrain.equipment[&right].contents[0].moles,
            stopped_moles
        );
        // A second client cannot overwrite an intervening valve edit.
        second.teleport([0.5, 81.0, 19.5]).await;
        let device = second.device(valve).await;
        let (yaw, pitch) = second.point_at(&device).await;
        second
            .send(ClientMessage::Equipment(
                0,
                EquipmentCommand::Configure {
                    id: valve,
                    revision: device.revision - 1,
                    yaw,
                    pitch,
                    enabled: false,
                    opening: 1.0,
                    pump_reversed: false,
                },
            ))
            .await;
        second.wait(|m| !m.container_error.is_empty()).await;
        assert_eq!(manager.lock().await.terrain.equipment[&valve].opening, 0.0);
        second.teleport([0.5, 81.0, 22.5]).await;
        first.configure(valve, false, 0.5, false).await;
        first
            .wait(|m| m.terrain.equipment[&right].contents[0].moles > stopped_moles + 1.0)
            .await;
        tokio::time::sleep(Duration::from_millis(250)).await;
        first.configure(pump, false, 1.0, false).await;
        tokio::time::sleep(Duration::from_millis(350)).await;
        let stopped = manager.lock().await.terrain.equipment[&right].contents[0].moles;
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(
            manager.lock().await.terrain.equipment[&right].contents[0].moles,
            stopped
        );
        let final_moles: f64 = manager
            .lock()
            .await
            .terrain
            .equipment
            .values()
            .flat_map(|e| &e.contents)
            .map(|c| c.moles)
            .sum();
        assert!((initial_moles - final_moles).abs() < initial_moles * 1e-12);
        {
            let world = manager.lock().await;
            let final_energy: f64 = world
                .terrain
                .equipment
                .values()
                .map(exa_server::process::stored_energy_j)
                .sum();
            let ledger = world.industry_ledger();
            assert!(ledger.pump_work_j > 0.0);
            assert!(
                (final_energy - initial_energy - ledger.pump_work_j).abs() < initial_energy * 1e-10
            );
            assert!(
                (final_moles - ledger.injected_moles + ledger.drained_moles).abs()
                    < initial_moles * 1e-12
            );
        }
        // A full-world checkpoint captures both endpoints and the work ledger together.
        checkpoint::round_trip(&*manager.lock().await, native, checkpoint::Scenario::Valve);

        first.teleport([-3.0, 81.0, 19.5]).await;
        let tank = first.device(left).await;
        first.point_at(&tank).await;
        tokio::time::sleep(Duration::from_millis(550)).await;
        first.chat(&format!("/industry drain {left}")).await;
        first.wait(|m| m.terrain.equipment[&left].is_empty()).await;
        second.wait(|m| m.terrain.equipment[&left].is_empty()).await;
        {
            let world = manager.lock().await;
            let ledger = world.industry_ledger();
            let moles: f64 = world
                .terrain
                .equipment
                .values()
                .map(exa_server::process::water_moles)
                .sum();
            let energy: f64 = world
                .terrain
                .equipment
                .values()
                .map(exa_server::process::stored_energy_j)
                .sum();
            assert!(ledger.drained_moles > 0.0);
            assert!(
                (moles - ledger.injected_moles + ledger.drained_moles).abs()
                    < initial_moles * 1e-12
            );
            assert!(
                (energy - ledger.injected_energy_j + ledger.drained_energy_j - ledger.pump_work_j)
                    .abs()
                    < initial_energy * 1e-10
            );
        }
        drop(first);
        drop(second);
        server.shutdown().await;
    })
    .await
    .expect("industrial flow scenario timed out");
}
