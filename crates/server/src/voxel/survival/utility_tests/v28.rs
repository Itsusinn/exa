use super::*;
use crate::industry_data::{self, UtilityData};
use exa_model::{
    utility::{
        GENERATOR_CAPACITY_MILLIJOULES, PURIFIER_CAPACITY, PURIFIER_MILLIJOULES_PER_SERVING,
    },
    UtilityInventory::{DrinkingWater, Fuel},
};

fn powered_world() -> VoxelWorld {
    let mut w = legacy_world();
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
fn v28_equipment_stocks_switches_and_balanced_transactions_roundtrip() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let w = powered_world();
    w.save(&path).unwrap();
    version(&path, 28);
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
fn v28_bad_stock_wrong_version_missing_devices_and_unbalanced_or_overflowing_totals_fail() {
    bad_industry(28);
}

#[test]
fn v29_rejects_the_same_invalid_industry_transactions() {
    bad_industry(29);
}

fn bad_industry(world_version: u32) {
    let dir = directory();
    let path = dir.path().join("world.bin");
    powered_world().save(&path).unwrap();
    if world_version == 28 {
        version(&path, 28);
    }
    assert_eq!(manifest(&path).version, world_version);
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
        assert!(!path.with_extension("v28.bak").exists());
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
fn utility_items_roundtrip_every_owner_in_v28_and_are_rejected_in_v27() {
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
        version(&path, 28);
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
        regions::v7_fixture(&path, &manifest(&path));
        version(&path, 27);
        assert!(rejected(&path).contains("unexpected utility item"));
    }
}
