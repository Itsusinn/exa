//! Independent component and energy audit of the native unit-control scenario.
use super::*;
use std::fs;

#[path = "../support/circuit.rs"]
mod circuit;

fn directory() -> std::path::PathBuf {
    circuit::directory("EXA_UNITS_RUN", "units")
}

#[test]
#[ignore = "Prepare a fresh pair of isolated native unit checkpoints"]
fn prepare() {
    let dir = directory();
    fs::create_dir(&dir).unwrap();
    let before = seed_world(&dir.join("source/world3d.bin"));
    let live = seed_world(&dir.join("live/world3d.bin"));
    assert_eq!(before.terrain.equipment, live.terrain.equipment);
    assert_eq!(before.industry_ledger(), live.industry_ledger());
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
    let _locks = circuit::stopped(&dir);
    let before = VoxelWorld::load(&dir.join("source/world3d.bin")).unwrap();
    let after = VoxelWorld::load(&dir.join("live/world3d.bin")).unwrap();
    circuit::revisions(
        &dir,
        [1, 2, 21].map(|id| after.terrain.equipment[&id].revision),
    );
    verify(&before, &after);
}
