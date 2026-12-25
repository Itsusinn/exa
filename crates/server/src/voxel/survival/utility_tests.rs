use super::{tests::fixture, *};
use crate::{
    assembly::tests::device,
    industry_data::{ExchangeLedger, UtilityLedger},
};
use exa_model::progression::{Profession, Skill};
use std::{fs, path::PathBuf};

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
    assert_eq!(save.version, 29);
    save
}

fn industry_path(path: &Path) -> PathBuf {
    path.with_extension("industry")
        .join(format!("{}.rkyv", manifest(path).industry_archive.unwrap()))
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
    format!("{err:#}")
}

fn equipment_world() -> VoxelWorld {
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

use crate::industry_data::{self, UtilityData};
use exa_model::{
    utility::{
        GENERATOR_CAPACITY_MILLIJOULES, PURIFIER_CAPACITY, PURIFIER_MILLIJOULES_PER_SERVING,
    },
    UtilityInventory::{DrinkingWater, Fuel},
};

fn powered_world() -> VoxelWorld {
    let mut w = equipment_world();
    // Non-contiguous IDs, two generators (one switched off) and two purifiers.
    for (id, kind, stock, enabled) in [
        (14, EquipmentKind::Generator, Some(Fuel(59_473_877)), true),
        (15, EquipmentKind::Cable, None, false),
        (16, EquipmentKind::WaterIntake, None, true),
        (
            17,
            EquipmentKind::WaterPurifier,
            Some(DrinkingWater(4)),
            true,
        ),
        (18, EquipmentKind::Generator, Some(Fuel(57_000_000)), false),
        (
            19,
            EquipmentKind::WaterPurifier,
            Some(DrinkingWater(2)),
            false,
        ),
    ] {
        let mut e = device(id, kind, [id as i32, 20, 22]);
        e.utility = stock;
        e.enabled = enabled;
        e.revision = id;
        w.terrain.equipment.insert(id, e);
    }
    w.industry.ledger_for_test_mut().utility = UtilityLedger {
        fuel_loaded_mj: 120_000_000,
        fuel_discarded_mj: 1_000_000,
        pump_mj: 123,
        intake_mj: 126_000,
        purifier_mj: 8 * PURIFIER_MILLIJOULES_PER_SERVING,
        produced: 8,
        collected: 2,
    };
    assert!(w.industry.ledger().valid_for(w.terrain.equipment.values()));
    w
}

#[test]
fn equipment_stocks_switches_and_balanced_transactions_roundtrip() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let w = powered_world();
    w.save(&path).unwrap();
    let ip = industry_path(&path);
    let archive = industry_data::read(&ip).unwrap();
    assert_eq!(archive.data_version, 8);
    assert_eq!(
        archive.equipment[3..7]
            .iter()
            .map(|e| e.kind.as_str())
            .collect::<Vec<_>>(),
        [
            "game:generator",
            "game:cable",
            "game:water_intake",
            "game:water_purifier"
        ]
    );
    let mut loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(loaded.industry.ledger(), w.industry.ledger());
    assert_eq!(loaded.terrain.equipment, w.terrain.equipment);
    let snapshot = fs::read(&path).unwrap();
    let original = fs::read(&ip).unwrap();
    let next = loaded
        .industry
        .ledger()
        .utility
        .checked_add(UtilityLedger {
            collected: 4,
            fuel_discarded_mj: 57_000_000,
            ..Default::default()
        })
        .unwrap();
    loaded.industry.ledger_for_test_mut().utility = next;
    // Saving only the ledger or only one stock update must not publish either.
    assert!(loaded.save(&path).is_err());
    loaded.terrain.equipment.get_mut(&18).unwrap().utility = Some(Fuel(0));
    assert!(loaded.save(&path).is_err());
    loaded.terrain.equipment.get_mut(&17).unwrap().utility = None;
    assert!(loaded.save(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), snapshot);
    assert_eq!(fs::read(&ip).unwrap(), original);
    loaded.terrain.equipment.get_mut(&17).unwrap().utility = Some(DrinkingWater(0));
    loaded.save(&path).unwrap();
    assert_eq!(manifest(&path).version, 29);
    let reopened = VoxelWorld::load(&path).unwrap();
    assert_eq!(reopened.terrain.equipment, loaded.terrain.equipment);
    assert_eq!(reopened.industry.ledger(), loaded.industry.ledger());
}

#[test]
fn invalid_industry_transactions_are_rejected() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    powered_world().save(&path).unwrap();
    let ip = industry_path(&path);
    let valid = industry_data::read(&ip).unwrap();
    for case in 0..20 {
        let mut bad = valid.clone();
        let ledger = &mut bad.ledger.utility;
        let stock = &mut bad.equipment;
        match case {
            0 => stock[3].utility = None,
            1 => stock[3].utility = Some(UtilityData::DrinkingWater(0)),
            2 => stock[4].utility = Some(UtilityData::Fuel(0)),
            3 => stock[5].utility = Some(UtilityData::DrinkingWater(0)),
            4 => stock[6].utility = Some(UtilityData::Fuel(0)),
            5 => stock[0].utility = Some(UtilityData::Fuel(0)),
            6 => {
                stock[3].utility = Some(UtilityData::Fuel(GENERATOR_CAPACITY_MILLIJOULES + 1));
                ledger.fuel_loaded_mj += GENERATOR_CAPACITY_MILLIJOULES + 1 - 59_473_877;
            }
            7 => {
                stock[6].utility = Some(UtilityData::DrinkingWater(PURIFIER_CAPACITY + 1));
                let extra = u64::from(PURIFIER_CAPACITY + 1 - 4);
                ledger.produced += extra;
                ledger.purifier_mj += extra * PURIFIER_MILLIJOULES_PER_SERVING;
                ledger.fuel_loaded_mj += extra * PURIFIER_MILLIJOULES_PER_SERVING;
            }
            8 => stock[4].enabled = true,
            9 => ledger.fuel_discarded_mj += 1,
            10 => ledger.pump_mj = u64::MAX,
            11 => ledger.intake_mj += 1,
            12 => {
                ledger.purifier_mj -= 1;
                ledger.pump_mj += 1;
            }
            13 => ledger.collected += 1,
            14 => ledger.produced = u64::MAX,
            15 => ledger.collected = u64::MAX,
            16 => {
                stock.remove(3);
            }
            17 => {
                stock.remove(6);
            }
            18 => bad.data_version = 7,
            _ => bad.ledger.pump_work_j = f64::NAN,
        }
        fs::remove_file(&ip).unwrap();
        industry_data::write_new(&ip, &bad).unwrap();
        let error = rejected(&path);
        let expected = match case {
            0..=8 => "invalid equipment facts",
            18 => "unsupported industry archive version",
            _ => "invalid industry exchange ledger",
        };
        assert!(error.contains(expected), "case {case}: {error}");
    }
}

#[test]
fn utility_ledger_stages_checked_credits_debits_and_servings() {
    let ledger = UtilityLedger::default()
        .checked_add(UtilityLedger {
            fuel_loaded_mj: u64::MAX,
            ..Default::default()
        })
        .unwrap();
    for bad in [
        UtilityLedger {
            fuel_loaded_mj: 1,
            ..Default::default()
        },
        UtilityLedger {
            produced: u64::MAX,
            ..Default::default()
        },
        UtilityLedger {
            fuel_discarded_mj: u64::MAX,
            pump_mj: 1,
            ..Default::default()
        },
        UtilityLedger {
            collected: 1,
            ..Default::default()
        },
        UtilityLedger {
            produced: 1,
            purifier_mj: PURIFIER_MILLIJOULES_PER_SERVING - 1,
            ..Default::default()
        },
    ] {
        assert_eq!(ledger.checked_add(bad), None);
    }
    let made = ledger
        .checked_add(UtilityLedger {
            produced: 2,
            purifier_mj: 2 * PURIFIER_MILLIJOULES_PER_SERVING,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(made.produced, 2);
    assert_eq!(
        made.checked_add(UtilityLedger {
            collected: 2,
            ..Default::default()
        })
        .unwrap()
        .collected,
        2
    );
}

#[test]
fn utility_items_roundtrip_every_owner_in_current_world() {
    let dir = directory();
    for (owner, kind) in [
        EquipmentKind::Generator,
        EquipmentKind::Cable,
        EquipmentKind::WaterIntake,
        EquipmentKind::WaterPurifier,
    ]
    .into_iter()
    .enumerate()
    {
        let path = dir.path().join(format!("world-{owner}.bin"));
        let (mut w, _rx) = fixture();
        let item = InventoryEntry {
            item_id: kind.item_id().into(),
            instance: None,
            quantity: 1,
        };
        match owner {
            0 => w.players.get_mut(&1).unwrap().character.inventory.slots[4] = Some(item),
            1 => w.containers.get_mut(&[26, 7, 30]).unwrap().items = vec![item],
            2 => w.ground.items_for_test_mut()[0].item_id = item.item_id,
            _ => {
                let p = w.players.get_mut(&2).unwrap();
                p.character.inventory.slots[4] = Some(item);
                p.hurt(injury::Damage::OutOfWorld);
                w.end_life(2);
            }
        }
        w.unregister_player(1);
        w.save(&path).unwrap();
        let loaded = VoxelWorld::load(&path).unwrap();
        assert_eq!(loaded.saved_players[&[1; 16]], w.saved_players[&[1; 16]]);
        assert_eq!(loaded.containers, w.containers);
        assert_eq!(
            loaded.ground.items_for_test().clone(),
            w.ground.items_for_test().clone()
        );
        assert_eq!(
            rmp_serde::to_vec(&loaded.survival.columns).unwrap(),
            rmp_serde::to_vec(&w.survival.columns).unwrap()
        );
    }
}

#[test]
fn old_industry_headers_never_replace_a_current_checkpoint() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    powered_world().save(&path).unwrap();
    let ip = industry_path(&path);
    let mut bytes = fs::read(&ip).unwrap();
    assert_eq!(&bytes[..8], b"DNGIND08");
    for digit in b'1'..=b'7' {
        bytes[7] = digit;
        fs::write(&ip, &bytes).unwrap();
        assert!(rejected(&path).contains("invalid archive magic"));
    }
}
