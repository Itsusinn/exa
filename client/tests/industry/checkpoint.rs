//! Save a separate live world without changing the legacy fixture pointer.
use super::VoxelWorld;
use std::{fs, io::Write, path::Path};

pub(super) fn live(
    native: Option<&Path>,
    source: &Path,
    world: &VoxelWorld,
    restored: &VoxelWorld,
) {
    if let Some(dir) = native {
        let live = dir.join("live").join(source.file_name().unwrap());
        world.save(&live).unwrap();
        let copy = VoxelWorld::load(&live).unwrap();
        assert_eq!(copy.terrain.equipment, restored.terrain.equipment);
        assert_eq!(copy.industry_ledger(), restored.industry_ledger());
    }
}

pub(super) fn operators(dir: &Path) {
    for name in ["inspector", "mechanic"] {
        write!(
            fs::File::create_new(dir.join(format!("live/{name}.uuid"))).unwrap(),
            "{}",
            uuid::Uuid::new_v4()
        )
        .unwrap();
    }
    fs::File::create_new(dir.join("ready")).unwrap();
}
