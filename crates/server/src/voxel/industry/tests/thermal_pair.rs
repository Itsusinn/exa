//! Isolate two operators with opposing sight lines to one unconnected heat exchanger.
use super::*;
use anyhow::ensure;
use exa_protocol::{HeatControlMode, ThermalSettings};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const NAMES: [&str; 2] = ["north.uuid", "south.uuid"];

fn directory() -> Result<PathBuf> {
    let value = std::env::var("EXA_THERMAL_PAIR_RUN")?;
    let id = value.parse::<i64>()?;
    ensure!(id > 0 && value == id.to_string());
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    ensure!(fs::symlink_metadata(&target)?.is_dir());
    Ok(target.join(format!("r10-thermal-pair-{id}")))
}

fn prepare(dir: &Path) -> Result<()> {
    fs::create_dir(dir)?;
    let ids = [Uuid::new_v4(), Uuid::new_v4()];
    for (id, name) in ids.into_iter().zip(NAMES) {
        write!(fs::File::create_new(dir.join(name))?, "{id}")?;
    }
    let (mut w, _a) = sandbox(*ids[0].as_bytes());
    let (tx, _b) = mpsc::channel(256);
    w.register_profile(2, *ids[1].as_bytes(), "operator".into(), tx)?;
    let exchanger = crate::assembly::tests::device(1, EquipmentKind::HeatExchanger, [-1, 81, 15]);
    w.terrain.equipment.insert(1, exchanger);
    *w.industry.next_equipment_id_for_test_mut() = 2;
    for (id, z) in [(1, 13.5), (2, 19.5)] {
        let p = w.players.get_mut(&id).unwrap();
        p.character.body.position = [0., 81., z];
        p.character.yaw = if id == 1 { std::f32::consts::PI } else { 0. };
        p.character.pitch = -0.35;
        let p = &w.players[&id];
        ensure!(w
            .equipment_target(id, p, p.character.yaw, p.character.pitch)
            .is_some_and(|hit| hit.equipment == Some(1)));
    }
    w.save(&dir.join("world.bin"))?;
    let w = VoxelWorld::load(&dir.join("world.bin"))?;
    let bags = ids.map(|id| w.saved_players[id.as_bytes()].restore().unwrap().1);
    fs::File::create_new(dir.join("before.mpk"))?.write_all(&rmp_serde::to_vec(&bags)?)?;
    let d = &w.terrain.equipment[&1];
    ensure!(
        w.mode == GameMode::Sandbox
            && d.revision == 0
            && d.thermal == Some(ThermalSettings::default())
    );
    Ok(())
}

#[test]
fn isolated_two_operator_sandbox() -> Result<()> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    let tmp = tempfile::tempdir_in(target)?;
    let root = tmp.path().join("thermal");
    prepare(&root)?;
    ensure!(prepare(&root).is_err());
    Ok(())
}

#[test]
#[ignore = "Create one fresh EXA_THERMAL_PAIR_RUN for native thermal control tests"]
fn prepare_thermal_pair() -> Result<()> {
    prepare(&directory()?)
}

#[test]
#[ignore = "Read only after thermal control conflict and server restart"]
fn stopped_thermal_pair() -> Result<()> {
    let dir = directory()?;
    ensure!(
        fs::symlink_metadata(&dir)?.is_dir()
            && fs::symlink_metadata(dir.join("reopened"))?.is_file()
    );
    let mut locks = vec![];
    for name in ["world.bin", "north.uuid", "south.uuid"] {
        let lock = fs::File::open(dir.join(format!("{name}.lock")))?;
        ensure!(lock.metadata()?.len() == 0);
        lock.try_lock()?;
        locks.push(lock);
    }
    let w = VoxelWorld::load(&dir.join("world.bin"))?;
    ensure!(
        w.mode == GameMode::Sandbox && w.saved_players.len() == 2 && w.terrain.equipment.len() == 1
    );
    let expected: [PlayerInventory; 2] = rmp_serde::from_slice(&fs::read(dir.join("before.mpk"))?)?;
    for (name, bag) in NAMES.into_iter().zip(expected) {
        let id = Uuid::parse_str(&fs::read_to_string(dir.join(name))?)?;
        let current = w.saved_players[id.as_bytes()].restore()?.1;
        ensure!(current.slots == bag.slots && current.selected == bag.selected);
    }
    let d = &w.terrain.equipment[&1];
    let revision = fs::read_to_string(dir.join("revision"))?.parse::<u64>()?;
    ensure!(
        revision >= 2
            && d.revision == revision
            && d.kind == EquipmentKind::HeatExchanger
            && d.origin == [-1, 81, 15]
    );
    ensure!(d.contents.is_empty() && d.internal_energy_j == 0.);
    ensure!(
        d.thermal
            == Some(ThermalSettings {
                mode: HeatControlMode::OutletTemperature,
                duty_fraction: 0.25,
                target_temperature_k: 350.
            })
    );
    eprintln!("Thermal audit revision={revision} target=350 K manual=25% inventories unchanged");
    Ok(())
}
