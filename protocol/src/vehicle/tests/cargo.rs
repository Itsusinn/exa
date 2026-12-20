use super::*;
use crate::{
    inventory_block, EquipmentKind, ItemDefinition, ItemInstance, ItemKind, UseEffect, AIR,
    BANDAGE, BERRIES, BLOCK_IDS, CROWBAR, DRINK, FIELD_SUPPLIES, LEGACY_PREFIX, MAX_ITEM_KEY,
    RATION, WATER,
};
use exa_model::vehicle::VehiclePart;

// Exercise the real catalog validator without a dependency on the server.
fn catalog() -> ItemRegistry {
    let row = |id: &str, kind| ItemDefinition {
        id: id.into(),
        name: id.into(),
        kind,
        legacy_name: None,
        stack_limit: ITEM_STACK_LIMIT,
        mass_g: None,
        volume_ml: None,
        durability_max: None,
        effect: None,
    };
    let mut rows = vec![
        row(FIELD_SUPPLIES, ItemKind::Supply),
        ItemDefinition {
            stack_limit: 2,
            ..row(BANDAGE, ItemKind::Supply)
        },
        ItemDefinition {
            stack_limit: 1,
            durability_max: Some(60),
            ..row(CROWBAR, ItemKind::Tool)
        },
    ];
    for (index, key) in BLOCK_IDS.into_iter().enumerate() {
        let block = index as u8;
        if !matches!(block, AIR | WATER) && inventory_block(block) == block {
            rows.push(row(
                &key.replace("game:", "exa:"),
                ItemKind::Block(key.into()),
            ));
        }
    }
    for kind in EquipmentKind::ALL {
        rows.push(row(kind.item_id(), ItemKind::Equipment(kind)));
    }
    for part in VehiclePart::ALL {
        rows.push(row(part.item_id(), ItemKind::Supply));
    }
    for id in [RATION, BERRIES, DRINK] {
        rows.push(ItemDefinition {
            effect: Some(if id == DRINK {
                UseEffect::Water(1)
            } else {
                UseEffect::Food(1)
            }),
            ..row(id, ItemKind::Supply)
        });
    }
    ItemRegistry::try_from(rows).unwrap()
}

fn cargo() -> VehicleCargo {
    let mut slots = std::array::from_fn(|_| None);
    slots[0] = Some(InventoryEntry {
        item_id: BANDAGE.into(),
        quantity: 2,
        instance: None,
    });
    slots[8] = Some(InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: [255; 16],
            durability: 13,
        }),
    });
    VehicleCargo {
        target: TARGET,
        slots: Some(slots),
    }
}

fn parked() -> VehicleSnapshot {
    VehicleSnapshot {
        driver: None,
        speed_mm_s: 0,
        ..moving()
    }
}

#[test]
fn private_box_requires_same_row_and_installed_mount_even_when_empty() {
    let items = catalog();
    let mut row = parked();
    let mut data = cargo();
    assert_eq!(row.durability[4], Some(0));
    assert!(data.valid_for(&row, &items));
    let bytes = roundtrip("private broken box with tool and holes", &data, 1600);
    let copy: VehicleCargo = rmp_serde::from_slice(&bytes).unwrap();
    let slots = copy.slots.unwrap();
    assert!(slots[1..8].iter().all(Option::is_none));
    let tool = slots[8].as_ref().unwrap().instance.unwrap();
    assert_eq!((tool.uuid, tool.durability), ([255; 16], 13));
    data.target.id += 1;
    assert!(!data.valid_for(&row, &items));
    data.target = VehicleTarget {
        revision: TARGET.revision - 1,
        ..TARGET
    };
    assert!(!data.valid_for(&row, &items));
    data.target = TARGET;
    row.durability[4] = Some(100);
    data.slots = Some(std::array::from_fn(|_| None));
    assert!(data.valid_for(&row, &items));
    roundtrip("private empty box", &data, 1600);
    let absent = VehicleCargo {
        target: TARGET,
        slots: None,
    };
    assert!(!absent.valid_for(&row, &items));
    row.durability[4] = None;
    assert!(!data.valid_for(&row, &items));
    assert!(!cargo().valid_for(&row, &items));
    assert!(absent.valid_for(&row, &items));
    roundtrip("private no box", &absent, 1600);
    row.durability[4] = Some(101);
    assert!(!data.valid_for(&row, &items));
}

#[test]
fn private_item_checks_follow_catalog_and_reject_duplicate_tool_identity() {
    let items = catalog();
    let row = parked();
    let mut data = cargo();
    let tool = data.slots.as_ref().unwrap()[8]
        .as_ref()
        .unwrap()
        .instance
        .unwrap();
    for (item_id, quantity, instance) in [
        (BANDAGE, 0, None),
        (BANDAGE, 3, None),
        (BANDAGE, 1, Some(tool)),
        ("exa:vehicle/unknown", 1, None),
        (CROWBAR, 1, None),
        (CROWBAR, 2, Some(tool)),
        (
            CROWBAR,
            1,
            Some(ItemInstance {
                uuid: [0; 16],
                ..tool
            }),
        ),
        (
            CROWBAR,
            1,
            Some(ItemInstance {
                durability: 0,
                ..tool
            }),
        ),
        (
            CROWBAR,
            1,
            Some(ItemInstance {
                durability: 61,
                ..tool
            }),
        ),
    ] {
        data.slots.as_mut().unwrap()[8] = Some(InventoryEntry {
            item_id: item_id.into(),
            quantity,
            instance,
        });
        assert!(
            !data.valid_for(&row, &items),
            "{item_id} {quantity} {instance:?}"
        );
    }
    let mut duplicate = cargo();
    let slots = duplicate.slots.as_mut().unwrap();
    slots[1] = slots[8].clone();
    assert!(!duplicate.valid_for(&row, &items));
}

#[test]
fn private_payload_bounds_legacy_keys_and_exact_slot_count() {
    let items = catalog();
    let row = parked();
    let key = format!(
        "{LEGACY_PREFIX}{}",
        "x".repeat(MAX_ITEM_KEY - LEGACY_PREFIX.len())
    );
    let mut data = VehicleCargo {
        target: TARGET,
        slots: Some(std::array::from_fn(|_| {
            Some(InventoryEntry {
                item_id: key.clone(),
                quantity: ITEM_STACK_LIMIT,
                instance: None,
            })
        })),
    };
    assert!(data.valid_for(&row, &items));
    roundtrip("private nine maximum legacy keys", &data, 1600);
    let slots = data.slots.as_mut().unwrap();
    // Conservative wire bound even before catalog validation. Legacy items
    // with instances are deliberately invalid for gameplay.
    for slot in slots.iter_mut().flatten() {
        slot.instance = Some(ItemInstance {
            uuid: [255; 16],
            durability: u32::MAX,
        });
        slot.quantity = u32::MAX;
    }
    assert!(!data.valid_for(&row, &items));
    roundtrip("private maximum field widths", &data, 1800);
    data.slots.as_mut().unwrap()[0]
        .as_mut()
        .unwrap()
        .item_id
        .push('x');
    assert!(!data.valid_for(&row, &items));
    assert!(rmp_serde::to_vec(&data).is_err());
    let raw = rmp_serde::to_vec(&(TARGET, data.slots)).unwrap();
    assert!(rmp_serde::from_slice::<VehicleCargo>(&raw).is_err());
    for len in [8, 10] {
        let raw = rmp_serde::to_vec(&(TARGET, vec![None::<InventoryEntry>; len])).unwrap();
        assert!(rmp_serde::from_slice::<VehicleCargo>(&raw).is_err());
    }
}
