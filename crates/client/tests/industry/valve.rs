//! Verify two operators controlling a running water circuit against a stopped baseline.
use super::*;
use std::fs;

fn directory() -> std::path::PathBuf {
    circuit::directory("EXA_VALVE_RUN", "valve")
}

#[tokio::test]
#[ignore = "Prepare two fresh hydraulic checkpoints and separate operator identities"]
async fn prepare() {
    let dir = directory();
    fs::create_dir(&dir).unwrap();
    valve_scenario(Some(&dir)).await;
    checkpoint::operators(&dir);
}

#[test]
#[ignore = "Audit control changes, net transfer and energy after reconnection"]
fn stopped() {
    let dir = directory();
    let _locks = circuit::lock_files(
        &dir,
        [
            "world.bin.lock",
            "inspector.uuid.lock",
            "mechanic.uuid.lock",
        ],
    );
    let source = VoxelWorld::load(&dir.join("source/world.bin")).unwrap();
    let live = VoxelWorld::load(&dir.join("live/world.bin")).unwrap();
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
