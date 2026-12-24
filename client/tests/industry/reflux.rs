//! Preserve the completed planning loop and verify only the four requested additions.
use super::*;
use std::fs;

#[path = "../support/circuit.rs"]
mod circuit;

fn directory() -> std::path::PathBuf {
    circuit::directory("EXA_REFLUX_RUN", "reflux")
}

#[test]
#[ignore = "Create an isolated planning loop for native controls"]
fn prepare() {
    let dir = directory();
    fs::create_dir(&dir).unwrap();
    let before = seed_world(&dir.join("source/world3d.bin"));
    let live = seed_world(&dir.join("live/world3d.bin"));
    assert_eq!(before.terrain.equipment, live.terrain.equipment);
    assert_eq!(before.industry_ledger(), live.industry_ledger());
    eprintln!("Reflux fixture devices {}", live.terrain.equipment.len());
    fs::File::create_new(dir.join("ready")).unwrap();
}

#[test]
#[ignore = "Audit the saved planning loop after native shutdown and restart"]
fn stopped() {
    let dir = directory();
    let _locks = circuit::stopped(&dir);
    let before = VoxelWorld::load(&dir.join("source/world3d.bin")).unwrap();
    let after = VoxelWorld::load(&dir.join("live/world3d.bin")).unwrap();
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
