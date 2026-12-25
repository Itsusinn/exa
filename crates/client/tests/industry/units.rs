//! Independent component and energy audit of the native unit-control scenario.
use super::*;
use std::fs;

fn directory() -> std::path::PathBuf {
    circuit::directory("EXA_UNITS_RUN", "units")
}

#[test]
#[ignore = "Prepare a fresh pair of isolated native unit checkpoints"]
fn prepare() {
    let dir = directory();
    let live = checkpoint::seed(&dir, seed_world);

    for id in [1, 2, 21] {
        assert!(!live.terrain.equipment[&id].unit_enabled);
    }
    eprintln!(
        "Stopped fixture device count {}",
        live.terrain.equipment.len()
    );
    fs::File::create_new(dir.join("ready")).unwrap();
}

fn amounts(w: &VoxelWorld, ids: &[u64]) -> BTreeMap<String, f64> {
    let mut values = BTreeMap::new();
    for &id in ids {
        for m in &w.terrain.equipment[&id].contents {
            *values.entry(m.material.clone()).or_default() += m.moles;
        }
    }
    values
}

fn verify(before: &VoxelWorld, after: &VoxelWorld) {
    let a = &before.terrain.equipment;
    let b = &after.terrain.equipment;
    assert_eq!(a.len(), b.len());
    for group in [&[1, 3, 4, 5][..], &[6, 7], &[8, 9], &[20, 22, 23]] {
        let old = amounts(before, group);
        let current = amounts(after, group);
        assert!(old.keys().eq(current.keys()));
        for (material, n) in old {
            assert!((n - current[&material]).abs() < 1e-5);
        }
    }
    for (id, old) in a {
        let new = &b[id];
        let mut expected = old.clone();
        if matches!(*id, 1 | 2 | 21) {
            assert!(new.revision >= 2);
            expected.revision = new.revision;
            expected.unit_enabled = *id == 1;
            expected.thermal = match *id {
                1 => Some(ThermalSettings {
                    mode: HeatControlMode::OutletTemperature,
                    duty_fraction: 0.70,
                    target_temperature_k: 340.,
                }),
                2 => Some(ThermalSettings {
                    mode: HeatControlMode::Manual,
                    duty_fraction: 0.75,
                    target_temperature_k: 330.,
                }),
                _ => None,
            };
        }
        if matches!(*id, 1 | 3..=9 | 20 | 22 | 23) {
            assert_ne!(old.contents, new.contents);
            expected.contents.clone_from(&new.contents);
            expected.internal_energy_j = new.internal_energy_j;
        }
        assert_eq!(&expected, new);
    }
    for id in [3, 6, 8, 20] {
        assert!(moles(&a[&id]) > moles(&b[&id]));
    }
    for id in [4, 5, 7, 9, 22, 23] {
        assert!(moles(&a[&id]) < moles(&b[&id]));
    }
    let mut ledger = before.industry_ledger().clone();
    let work = after.industry_ledger().pump_work_j - ledger.pump_work_j;
    assert!(work > 0.);
    ledger.pump_work_j = after.industry_ledger().pump_work_j;
    assert_eq!(&ledger, after.industry_ledger());
    let residual = totals(b).1 - totals(a).1 - work;
    assert!(residual.abs() < 0.1, "Energy residual {residual} J");
    let [bottom, product, left, right] = [4, 5, 22, 23].map(|id| moles(&b[&id]) - moles(&a[&id]));
    eprintln!("Products {bottom} and {product} mol, tee branches {left} and {right} mol, pump work {work} J, energy residual {residual} J");
}

#[test]
#[ignore = "Read both checkpoints after native shutdown and restart"]
fn stopped() {
    let dir = directory();
    let (_locks, before, after) = checkpoint::stopped(&dir, false);
    circuit::revisions(
        &dir,
        [1, 2, 21].map(|id| after.terrain.equipment[&id].revision),
    );
    verify(&before, &after);
}

use exa_server::{
    industry_data::{ExchangeLedger, IndustryArchive},
    process,
};
use std::{collections::BTreeMap, path::Path};
#[path = "../../../server/tests/support/units_fixture.rs"]
mod units_fixture;
impl Peer {
    async fn toggle(&mut self, id: u64, enabled: bool, request_id: u64) -> ClientMessage {
        let (stance, target) = match id {
            1 => ([1.5, 81.0, 13.5], [1.5, 82.0, 16.5]),
            2 => ([9.5, 81.0, 13.5], [8.0, 83.0, 16.5]),
            21 => ([24.5, 81.0, 13.5], [24.5, 81.5, 16.5]),
            _ => unreachable!(),
        };
        self.teleport(stance).await;
        let model = self.model.lock().await;
        let (yaw, pitch) = aim(model.body.position, target);
        let command = ClientMessage::Equipment(
            0,
            EquipmentCommand::SetUnitEnabled {
                request_id,
                id,
                revision: model.terrain.equipment[&id].revision,
                yaw,
                pitch,
                enabled,
            },
        );
        drop(model);
        self.send(command.clone()).await;
        self.wait(|m| {
            m.terrain
                .equipment
                .get(&id)
                .is_some_and(|d| d.unit_enabled == enabled)
        })
        .await;
        command
    }
}
fn moles(d: &Equipment) -> f64 {
    d.contents.iter().map(|c| c.moles).sum()
}
fn totals(devices: &BTreeMap<u64, Equipment>) -> (BTreeMap<String, f64>, f64) {
    let mut amounts = BTreeMap::new();
    for d in devices.values() {
        for c in &d.contents {
            *amounts.entry(c.material.clone()).or_default() += c.moles;
        }
    }
    (
        amounts,
        devices.values().map(process::stored_energy_j).sum(),
    )
}
fn close(a: f64, b: f64) {
    assert!(
        (a - b).abs() <= 1e-7 * a.abs().max(b.abs()).max(1.0),
        "{a} != {b}"
    );
}
fn seed_world(path: &Path) -> VoxelWorld {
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
    let mut devices = units_fixture::fixture([0, 81, 16]);
    for (id, amounts, t) in [
        (1, [1500.0, 1500.0], 330.0),
        (3, [7000.0, 7000.0], 330.0),
        (4, [200.0, 200.0], 320.0),
        (5, [200.0, 200.0], 310.0),
        (20, [7000.0, 7000.0], 330.0),
        (22, [7000.0, 7000.0], 330.0),
        (23, [7000.0, 7000.0], 330.0),
    ] {
        process::charge(devices.get_mut(&id).unwrap(), amounts, t).unwrap();
    }
    process::fill_water(devices.get_mut(&6).unwrap(), 4000.0, 365.0).unwrap();
    process::fill_water(devices.get_mut(&8).unwrap(), 4000.0, 300.0).unwrap();
    let occupied: std::collections::BTreeSet<_> = devices
        .values()
        .flat_map(exa_simulation::equipment::occupied_cells)
        .collect();
    for d in devices.values().filter(|d| {
        matches!(
            d.kind,
            EquipmentKind::Tank | EquipmentKind::Vessel | EquipmentKind::Condenser
        )
    }) {
        for x in d.origin[0]..d.origin[0] + d.size()[0] {
            for z in d.origin[2]..d.origin[2] + d.size()[2] {
                let p = [x, d.origin[1] - 1, z];
                if !occupied.contains(&p) {
                    world.terrain.set(p, STONE);
                }
            }
        }
    }
    let mut ledger = ExchangeLedger::default();
    for d in devices.values().filter(|d| !d.is_empty()) {
        if d.kind == EquipmentKind::Tank {
            ledger.injected_moles += moles(d);
            ledger.injected_energy_j += process::stored_energy_j(d);
        } else {
            let n = exa_server::thermo::amounts_from_materials(&d.contents).unwrap();
            for (a, b) in ledger.hydro_injected_moles.iter_mut().zip(n) {
                *a += b;
            }
            ledger.hydro_injected_energy_j += process::stored_energy_j(d);
        }
    }
    world.save(path).unwrap();
    let archive_path = std::fs::read_dir(path.with_extension("industry"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let old = exa_server::industry_data::read(&archive_path).unwrap();
    world.terrain.equipment.replace(devices);
    let archive = IndustryArchive::capture(
        &world.terrain,
        old.seed,
        old.last_update,
        old.generation,
        1,
        1000,
        ledger,
    )
    .unwrap();
    // This is the sole empty archive of a freshly generated isolated test world.
    std::fs::remove_file(&archive_path).unwrap();
    exa_server::industry_data::write_new(&archive_path, &archive).unwrap();
    VoxelWorld::load(path).unwrap()
}

#[tokio::test]
async fn industrial_units_conserve_and_sync() {
    tokio::time::timeout(Duration::from_secs(180), async {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/industry-units-quic")
            .join(uuid::Uuid::new_v4().to_string());
        let path = folder.join("world3d.bin");
        let world = seed_world(&path);
        let initial = totals(&world.terrain.equipment);
        let initial_product = moles(&world.terrain.equipment[&5]);
        let initial_tee = [
            moles(&world.terrain.equipment[&22]),
            moles(&world.terrain.equipment[&23]),
        ];
        let manager = Arc::new(Mutex::new(world));

        let (address, cert, server) = loopback::Server::start(manager.clone());
        let mut a =
            Peer::connect_with_timeout(address, cert.clone(), 197, Duration::from_secs(30)).await;
        let mut b = Peer::connect_with_timeout(address, cert, 198, Duration::from_secs(30)).await;
        a.teleport([1.5, 81.0, 13.5]).await;
        b.teleport([2.5, 81.0, 13.5]).await;
        a.wait(|m| m.terrain.equipment.contains_key(&21)).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(totals(&manager.lock().await.terrain.equipment), initial);
        a.toggle(1, true, 1).await;
        let start = a.toggle(2, true, 2).await;
        a.wait(|m| {
            m.terrain
                .equipment
                .get(&5)
                .is_some_and(|d| moles(d) > initial_product + 1e-7)
        })
        .await;
        b.wait(|m| {
            m.terrain
                .equipment
                .get(&5)
                .is_some_and(|d| moles(d) > initial_product + 1e-7)
        })
        .await;
        // Inputs and the other player's snapshots still progress during real property work.
        b.send(ClientMessage::Input3d {
            generation: 0,
            seq: 1,
            input: PlayerInput::default(),
        })
        .await;
        b.wait(|m| m.last_ack() >= 1).await;
        let revision = a.model.lock().await.terrain.equipment[&2].revision;
        a.send(start.clone()).await;
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(
            a.model.lock().await.terrain.equipment[&2].revision,
            revision
        );
        a.toggle(1, false, 3).await;
        a.toggle(2, false, 4).await;
        // An earlier request cannot restart a stopped unit or duplicate a control transaction.
        a.send(start).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!manager.lock().await.terrain.equipment[&2].unit_enabled);
        a.toggle(21, true, 5).await;
        a.wait(|m| {
            [22, 23].into_iter().zip(initial_tee).all(|(id, before)| {
                m.terrain
                    .equipment
                    .get(&id)
                    .is_some_and(|d| moles(d) > before + 1e-7)
            })
        })
        .await;
        a.toggle(21, false, 6).await;
        let (saved, ledger) = {
            let w = manager.lock().await;
            let final_totals = totals(&w.terrain.equipment);
            assert_eq!(
                initial.0.keys().collect::<Vec<_>>(),
                final_totals.0.keys().collect::<Vec<_>>()
            );
            for (key, amount) in &initial.0 {
                close(*amount, final_totals.0[key]);
            }
            close(initial.1 + w.industry_ledger().pump_work_j, final_totals.1);
            assert_eq!(w.industry_ledger().heat_added_j, 0.0);
            assert_eq!(w.industry_ledger().heat_removed_j, 0.0);
            for id in [6, 7, 8, 9] {
                assert!(w.terrain.equipment[&id]
                    .contents
                    .iter()
                    .all(|c| c.material == process::WATER_MATERIAL));
            }
            for id in [1, 3, 4, 5, 20, 22, 23] {
                assert!(w.terrain.equipment[&id]
                    .contents
                    .iter()
                    .all(|c| c.material != process::WATER_MATERIAL));
            }
            w.save(&path).unwrap();
            (
                w.terrain.equipment.values().map(facts).collect::<Vec<_>>(),
                w.industry_ledger().clone(),
            )
        };
        drop(a);
        drop(b);
        server.shutdown().await;
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(
            restored
                .terrain
                .equipment
                .values()
                .map(facts)
                .collect::<Vec<_>>(),
            saved
        );
        assert_eq!(*restored.industry_ledger(), ledger);
        assert!(restored
            .terrain
            .equipment
            .values()
            .all(|d| d.reading.is_none()));
    })
    .await
    .expect("bounded process unit integration test");
}
