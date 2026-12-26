//! Reopen every checkpoint. Create the second, mutable copy only for a native run.
use super::geometry::construction_pad;
use exa_protocol::{Equipment, EquipmentKind, STONE};
use exa_server::industry_data::{ExchangeLedger, IndustryArchive};
use exa_server::voxel::VoxelWorld;
use std::{fs, io::Write, path::Path};

pub(super) fn facts(device: &Equipment) -> Equipment {
    let mut value = device.clone();
    value.reading = None;
    value
}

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

// Seed only the sole empty archive in a fresh test directory.
pub(super) fn seed_devices(
    path: &Path,
    devices: std::collections::BTreeMap<u64, Equipment>,
    ledger: Option<ExchangeLedger>,
    supported_tanks: bool,
) -> VoxelWorld {
    let mut world = construction_pad(-32..64, -32..64, 110);
    let occupied: std::collections::BTreeSet<_> = devices
        .values()
        .flat_map(exa_simulation::equipment::occupied_cells)
        .collect();
    for d in devices.values().filter(|d| {
        matches!(d.kind, EquipmentKind::Vessel | EquipmentKind::Condenser)
            || supported_tanks && d.kind == EquipmentKind::Tank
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
    world.save(path).unwrap();
    let mut files = fs::read_dir(path.with_extension("industry")).unwrap();
    let archive_path = files.next().unwrap().unwrap().path();
    assert!(files.next().is_none());
    let old = exa_server::industry_data::read(&archive_path).unwrap();
    world.terrain.equipment.replace(devices);
    let archive = IndustryArchive::capture(
        &world.terrain,
        old.seed,
        old.last_update,
        old.generation,
        1,
        1000,
        ledger.unwrap_or(old.ledger),
    )
    .unwrap();
    // This is the sole empty archive of a freshly generated isolated test world.
    std::fs::remove_file(&archive_path).unwrap();
    exa_server::industry_data::write_new(&archive_path, &archive).unwrap();
    VoxelWorld::load(path).unwrap()
}
