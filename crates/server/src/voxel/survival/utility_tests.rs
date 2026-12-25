//! End-to-end world migration, including the four immutable archive directories.
mod v28;
use super::{tests::fixture, *};
use crate::{
    assembly::tests::device,
    industry_data::{ExchangeLedger, UtilityLedger},
};
use exa_model::progression::{Profession, Skill};
use std::{fs, path::PathBuf};

const ARCHIVES: [&str; 4] = ["chunks", "players", "entities", "industry"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r6-c1-validation")
}

fn directory() -> tempfile::TempDir {
    fs::create_dir_all(root()).unwrap();
    tempfile::tempdir_in(root()).unwrap()
}

fn manifest(path: &Path) -> Save {
    let bytes = fs::read(path).unwrap();
    assert_eq!(&bytes[..8], b"DNG3D001");
    let save: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
    if save.version == 29 {
        assert_eq!(&bytes[8..12], &[0xdc, 0, 16, 29]);
        assert!(save.frontier.is_some());
    } else {
        assert_eq!(bytes[8], 0x9f);
        assert!(save.frontier.is_none());
    }
    save
}

fn industry_path(path: &Path) -> PathBuf {
    path.with_extension("industry")
        .join(format!("{}.rkyv", manifest(path).industry_archive.unwrap()))
}

fn version(path: &Path, version: u32) {
    regions::legacy_manifest(path, version);
    assert_eq!(manifest(path).version, version);
}

fn rejected(path: &Path) -> String {
    let bytes = fs::read(path).unwrap();
    let ip = industry_path(path);
    let before = fs::read(&ip).ok();
    let err = VoxelWorld::open_or_create(path, GameMode::Sandbox)
        .err()
        .expect("accepted invalid checkpoint");
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(fs::read(ip).ok(), before);
    assert!(!path.with_extension("v27.bak").exists());
    format!("{err:#}")
}

fn legacy_world() -> VoxelWorld {
    let (mut w, _rx) = fixture();
    let p = w.players.get_mut(&1).unwrap();
    assert!(p
        .character
        .progression
        .select_profession(Profession::Mechanic));
    assert!(p.character.progression.practice(Skill::Carpentry, 8));
    w.unregister_player(1);
    let mut pump = device(4, EquipmentKind::Pump, [26, 20, 26]);
    pump.revision = 6;
    pump.enabled = true;
    pump.pump_reversed = true;
    w.terrain.equipment.insert(4, pump);
    let mut tank = device(9, EquipmentKind::Tank, [28, 20, 26]);
    tank.contents.push(exa_model::MaterialAmount {
        material: "game:water".into(),
        moles: 51.0,
    });
    tank.internal_energy_j = 1234.5;
    w.terrain.equipment.insert(9, tank);
    let mut unit = device(12, EquipmentKind::Reboiler, [31, 20, 26]);
    unit.unit_enabled = true;
    w.terrain.equipment.insert(12, unit);
    *w.industry.revision_for_test_mut() = 30;
    *w.industry.next_equipment_id_for_test_mut() = 37;
    *w.industry.ledger_for_test_mut() = ExchangeLedger {
        injected_moles: 52.,
        drained_moles: 1.,
        injected_energy_j: 12345.,
        drained_energy_j: 765.,
        pump_work_j: 123.125,
        hydro_injected_moles: [4., 5.],
        hydro_drained_moles: [2., 3.],
        hydro_injected_energy_j: -15.,
        hydro_drained_energy_j: -17.,
        heat_added_j: 517.,
        heat_removed_j: 618.,
        utility: UtilityLedger::default(),
    };
    w
}

fn write_v27(path: &Path) -> VoxelWorld {
    let w = legacy_world();
    w.save(path).unwrap();
    regions::v7_fixture(path, &manifest(path));
    version(path, 27);
    w
}

fn check_upgrade(path: &Path) -> VoxelWorld {
    let bytes = fs::read(path).unwrap();
    let old = manifest(path);
    assert_eq!(old.version, 27);
    assert_eq!(&fs::read(industry_path(path)).unwrap()[..8], b"DNGIND07");
    assert!(
        old.survival
            .as_ref()
            .unwrap()
            .progression
            .as_ref()
            .unwrap()
            .len()
            >= 2
    );
    let mut files = Vec::new();
    for ext in ARCHIVES {
        let before = files.len();
        for entry in fs::read_dir(path.with_extension(ext)).unwrap() {
            let entry = entry.unwrap();
            files.push((ext, entry.file_name(), fs::read(entry.path()).unwrap()));
        }
        assert!(files.len() > before);
    }
    let loaded = VoxelWorld::open_or_create(path, GameMode::Sandbox).unwrap();
    assert_eq!(loaded.mode, GameMode::Survival);
    assert_eq!(loaded.industry.ledger().utility, UtilityLedger::default());
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(fs::read(path.with_extension("v27.bak")).unwrap(), bytes);
    loaded.checkpoint().unwrap();
    let new = manifest(path);
    assert_eq!(new.version, 29);
    assert_eq!(
        rmp_serde::to_vec(&new.towns).unwrap(),
        rmp_serde::to_vec(&old.towns).unwrap()
    );
    assert_eq!(
        rmp_serde::to_vec(&new.survival).unwrap(),
        rmp_serde::to_vec(&old.survival).unwrap()
    );
    assert_eq!(&fs::read(industry_path(path)).unwrap()[..8], b"DNGIND08");
    let reopened = VoxelWorld::load(path).unwrap();
    assert_eq!(reopened.saved_players, loaded.saved_players);
    assert_eq!(reopened.industry.ledger(), loaded.industry.ledger());
    assert_eq!(reopened.terrain, loaded.terrain);
    assert_eq!(reopened.clock, loaded.clock);
    let rollback = path.with_file_name("rollback.bin");
    fs::copy(path.with_extension("v27.bak"), &rollback).unwrap();
    for (ext, name, data) in files {
        let copy = path.with_extension(format!("v27.bak.{ext}")).join(&name);
        assert_eq!(fs::read(&copy).unwrap(), data);
        let folder = rollback.with_extension(ext);
        fs::create_dir_all(&folder).unwrap();
        fs::copy(copy, folder.join(name)).unwrap();
    }
    let restored = VoxelWorld::load(&rollback).unwrap();
    assert_eq!(restored.saved_players, reopened.saved_players);
    assert_eq!(restored.terrain, reopened.terrain);
    assert_eq!(restored.industry.ledger(), reopened.industry.ledger());
    reopened
}

#[test]
fn exact_v27_preserves_old_controls_ledger_progression_and_recoverable_backups() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let w = write_v27(&path);
    let mut reopened = check_upgrade(&path);
    assert_eq!(reopened.terrain.equipment, w.terrain.equipment);
    assert_eq!(reopened.industry.ledger(), w.industry.ledger());
    assert_eq!(reopened.industry.revision(), 30);
    assert_eq!(reopened.industry.next_equipment_id(), 37);
    let (tx, _rx) = mpsc::channel(64);
    reopened
        .register_profile(3, [1; 16], "renamed".into(), tx)
        .unwrap();
    assert_eq!(
        reopened.players[&3].character.progression,
        w.survival.progression.unwrap()[&[1; 16]]
    );
}

#[test]
#[ignore = "requires an isolated copy of an R5 two-player graphics checkpoint in target/r6-c1-validation/r5-copy"]
fn replay_r5_graphics_v27_checkpoint() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let source = root().join("r5-copy/world3d.bin");
    fs::copy(&source, &path).unwrap();
    for ext in ARCHIVES {
        let dest = path.with_extension(ext);
        fs::create_dir(&dest).unwrap();
        for entry in fs::read_dir(source.with_extension(ext)).unwrap() {
            let file = entry.unwrap();
            fs::copy(file.path(), dest.join(file.file_name())).unwrap();
        }
    }
    check_upgrade(&path);
}

#[test]
fn v27_rejects_mixed_versions_and_failed_backups_preserve_original() {
    let dir = directory();
    let path = dir.path().join("old.bin");
    legacy_world().save(&path).unwrap();
    version(&path, 27);
    rejected(&path);
    let (ip, _) = regions::v7_fixture(&path, &manifest(&path));
    version(&path, 28);
    rejected(&path);
    version(&path, 27);
    let good = fs::read(&ip).unwrap();
    let original = crate::industry_data::read_v7(&ip).unwrap();
    for case in 0..5 {
        let mut bad = original.clone();
        let expected = match case {
            0 => {
                bad.ledger.hydro_injected_energy_j = f64::NAN;
                "invalid industry exchange ledger"
            }
            1 => {
                bad.thermo_revision.push_str("-future");
                "unsupported thermodynamic model"
            }
            2 => {
                bad.equipment[0].kind = "game:cable".into();
                "unknown saved equipment kind"
            }
            3 => {
                bad.next_id = 12;
                "future equipment identity"
            }
            _ => {
                bad.last_update += 1;
                "industry checkpoint identity mismatch"
            }
        };
        fs::remove_file(&ip).unwrap();
        crate::industry_data::write_v7_fixture(&ip, bad).unwrap();
        assert!(rejected(&path).contains(expected));
    }
    fs::remove_file(&ip).unwrap();
    rejected(&path);
    fs::write(&ip, &good[..good.len() - 1]).unwrap();
    rejected(&path);
    fs::write(&ip, &good).unwrap();
    let bytes = fs::read(&path).unwrap();
    let conflict = path.with_extension("v27.bak.industry");
    fs::write(&conflict, b"reserved").unwrap();
    assert!(VoxelWorld::open_or_create(&path, GameMode::Survival).is_err());
    assert_eq!(fs::read(conflict).unwrap(), b"reserved");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::read(&ip).unwrap(), good);
    VoxelWorld::load(&path).unwrap();
    assert_eq!(fs::read(path.with_extension("v27.1.bak")).unwrap(), bytes);
    assert_eq!(
        fs::read(
            path.with_extension("v27.1.bak.industry")
                .join(ip.file_name().unwrap())
        )
        .unwrap(),
        good
    );
}
