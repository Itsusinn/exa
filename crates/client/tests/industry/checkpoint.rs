//! Reopen every checkpoint. Create the second, mutable copy only for a native run.
use super::{facts, VoxelWorld};
use std::{fs, io::Write, path::Path};
pub(super) enum Scenario {
    Assembly,
    Valve,
    Single,
}
pub(super) fn round_trip(
    world: &VoxelWorld,
    native: Option<&Path>,
    scenario: Scenario,
) -> VoxelWorld {
    let file = match scenario {
        Scenario::Assembly | Scenario::Valve => "world.bin",
        Scenario::Single => "world3d.bin",
    };
    let flow = matches!(scenario, Scenario::Valve);
    let path = native
        .map_or_else(
            || {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join(if flow {
                        "../../target/industry-flow-quic"
                    } else {
                        "../../target/industry-quic"
                    })
                    .join(uuid::Uuid::new_v4().to_string())
            },
            |root| root.join("source"),
        )
        .join(if native.is_none() {
            "world3d.bin"
        } else {
            file
        });
    world.save(&path).unwrap();
    let restored = VoxelWorld::load(&path).unwrap();
    assert_eq!(
        restored.terrain.equipment.len(),
        world.terrain.equipment.len()
    );
    for (id, device) in &world.terrain.equipment {
        assert_eq!(restored.terrain.equipment[id], facts(device));
    }
    assert_eq!(restored.industry_ledger(), world.industry_ledger());
    if let Some(dir) = native {
        let live = dir.join("live").join(file);
        world.save(&live).unwrap();
        let copy = VoxelWorld::load(&live).unwrap();
        assert_eq!(copy.terrain.equipment, restored.terrain.equipment);
        assert_eq!(copy.industry_ledger(), restored.industry_ledger());
    }
    if flow && native.is_none() {
        println!(
            "EXA_SANDBOX_SOURCE={}",
            path.parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
        );
    }
    restored
}

pub(super) fn seed(dir: &Path, seed: fn(&Path) -> VoxelWorld) -> VoxelWorld {
    fs::create_dir(dir).unwrap();
    let before = seed(&dir.join("source/world3d.bin"));
    let live = seed(&dir.join("live/world3d.bin"));
    assert_eq!(before.terrain.equipment, live.terrain.equipment);
    assert_eq!(before.industry_ledger(), live.industry_ledger());
    live
}

pub(super) fn stopped(dir: &Path, paired: bool) -> (Vec<fs::File>, VoxelWorld, VoxelWorld) {
    use super::circuit;
    let (locks, file) = if paired {
        (
            circuit::lock_files(
                dir,
                [
                    "world.bin.lock",
                    "inspector.uuid.lock",
                    "mechanic.uuid.lock",
                ],
            )
            .into(),
            "world.bin",
        )
    } else {
        (circuit::stopped(dir).into(), "world3d.bin")
    };
    let load = |part: &str| VoxelWorld::load(&dir.join(part).join(file)).unwrap();
    (locks, load("source"), load("live"))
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
