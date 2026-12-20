use super::*;
use exa_model::{
    block::{AIR, BLOCK_IDS, WATER},
    furniture::inventory_block,
    item::{
        ItemDefinition, ItemInstance, ItemKind, UseEffect, BANDAGE, BERRIES, CROWBAR, DRINK,
        FIELD_SUPPLIES, ITEM_STACK_LIMIT, RATION,
    },
    utility::GENERATOR_CAPACITY_MILLIJOULES,
    EquipmentKind,
    UtilityInventory::{DrinkingWater, Fuel},
};
use std::sync::LazyLock;
use TransferError::*;
use TransferRequest::*;

// As in the R5 crafting tests, exercise the real registry validator and
// indexes without linking the server's asset loader into shared simulation.
static ITEMS: LazyLock<ItemRegistry> = LazyLock::new(|| {
    let row = |id: &str, kind| ItemDefinition {
        id: id.into(),
        name: id.into(),
        legacy_name: None,
        kind,
        stack_limit: ITEM_STACK_LIMIT,
        mass_g: None,
        volume_ml: None,
        durability_max: None,
        effect: None,
    };
    let mut rows = vec![
        row(FIELD_SUPPLIES, ItemKind::Supply),
        row(BANDAGE, ItemKind::Supply),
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
    for part in exa_model::vehicle::VehiclePart::ALL {
        rows.push(row(part.item_id(), ItemKind::Supply));
    }
    for id in [RATION, BERRIES, DRINK] {
        rows.push(ItemDefinition {
            effect: Some(if id == DRINK {
                UseEffect::Water(5000)
            } else {
                UseEffect::Food(1)
            }),
            ..row(id, ItemKind::Supply)
        });
    }
    ItemRegistry::try_from(rows).unwrap()
});

fn stack(id: &str, quantity: u32) -> Option<InventoryEntry> {
    Some(InventoryEntry {
        item_id: id.into(),
        quantity,
        instance: None,
    })
}

fn bag() -> PlayerInventory {
    let mut bag = PlayerInventory {
        revision: 17,
        selected: 8,
        ..Default::default()
    };
    bag.slots[0] = stack("exa:wood", 4);
    bag.slots[8] = Some(InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: [7; 16],
            durability: 31,
        }),
    });
    bag.slots[9] = stack("legacy:exa:wood", 1);
    bag
}

fn run(
    request: TransferRequest,
    inventory: &PlayerInventory,
    utility: UtilityInventory,
) -> Result<TransferCandidate, TransferError> {
    let before = inventory.clone();
    let result = request.apply(&ITEMS, inventory, inventory.revision, Some(utility));
    assert_eq!(*inventory, before);
    result
}

#[test]
fn loads_one_from_the_exact_slot_and_credits_only_new_work() {
    for (id, credit) in [
        ("exa:wood", 240_000_000),
        ("exa:birch_wood", 240_000_000),
        ("exa:pine_wood", 240_000_000),
        ("exa:plank", 60_000_000),
        ("exa:coal_ore", 960_000_000),
    ] {
        let mut initial = bag();
        initial.slots[0] = stack(id, 64);
        initial.slots[35] = stack(id, 2);
        let next = run(LoadFuel { slot: 35 }, &initial, Fuel(123)).unwrap();
        let mut expected = initial;
        expected.revision += 1;
        expected.slots[35] = stack(id, 1);
        assert_eq!(next.inventory, expected);
        assert_eq!(next.change.utility(), Fuel(credit + 123));
        assert!(
            matches!(next.change, TransferChange::Loaded { added_millijoules, .. }
            if added_millijoules == credit)
        );
    }
}

#[test]
fn invalid_empty_or_nonfuel_slot_never_uses_another_stack() {
    let mut initial = bag();
    initial.slots[10] = stack("exa:iron_ore", 1);
    for (slot, error) in [
        (36, Inventory(CraftError::InvalidSlot)),
        (255, Inventory(CraftError::InvalidSlot)),
        (35, EmptySlot),
        (8, NotFuel),
        (9, NotFuel),
        (10, NotFuel),
    ] {
        assert_eq!(run(LoadFuel { slot }, &initial, Fuel(0)), Err(error));
    }
}

#[test]
fn one_millijoule_short_rejects_until_the_live_balance_has_room() {
    let mut initial = bag();
    initial.slots[1] = stack("exa:coal_ore", 1);
    let request = LoadFuel { slot: 1 };
    let boundary = GENERATOR_CAPACITY_MILLIJOULES - 960_000_000;
    for mj in [boundary + 1, GENERATOR_CAPACITY_MILLIJOULES] {
        assert_eq!(run(request, &initial, Fuel(mj)), Err(FuelCapacity));
    }
    let next = run(request, &initial, Fuel(boundary)).unwrap();
    assert_eq!(next.change.utility(), Fuel(GENERATOR_CAPACITY_MILLIJOULES));
    assert_eq!(next.inventory.slots[1], None);
}

#[test]
fn full_batch_merges_existing_drinks_then_splits_and_preserves_tools() {
    let mut initial = bag();
    initial.slots[12] = stack(DRINK, 60);
    initial.slots[35] = stack(DRINK, 62);
    let next = run(CollectWater { servings: 64 }, &initial, DrinkingWater(64)).unwrap();
    let mut expected = initial;
    expected.revision += 1;
    expected.slots[12] = stack(DRINK, 64);
    expected.slots[35] = stack(DRINK, 64);
    expected.slots[1] = stack(DRINK, 58);
    assert_eq!(next.inventory, expected);
    assert_eq!(next.change.utility(), DrinkingWater(0));
    assert!(matches!(
        next.change,
        TransferChange::Collected {
            taken_servings: 64,
            ..
        }
    ));
}

#[test]
fn collection_uses_the_registry_stack_limit() {
    let mut rows: Vec<_> = ITEMS.iter().cloned().collect();
    rows.iter_mut().find(|d| d.id == DRINK).unwrap().stack_limit = 3;
    let items = ItemRegistry::try_from(rows).unwrap();
    let initial = bag();
    let next = CollectWater { servings: 7 }
        .apply(&items, &initial, 17, Some(DrinkingWater(9)))
        .unwrap();
    assert_eq!(next.change.utility(), DrinkingWater(2));
    assert_eq!(
        &next.inventory.slots[1..4],
        &[stack(DRINK, 3), stack(DRINK, 3), stack(DRINK, 1)]
    );
}

#[test]
fn partial_space_rejects_the_whole_batch() {
    let mut initial = bag();
    initial.slots.fill(stack("exa:stone", 64));
    initial.slots[35] = stack(DRINK, 61);
    let stock = DrinkingWater(9);
    assert_eq!(
        run(CollectWater { servings: 4 }, &initial, stock),
        Err(Inventory(CraftError::NoSpace))
    );
    let next = run(CollectWater { servings: 3 }, &initial, stock).unwrap();
    assert_eq!(next.change.utility(), DrinkingWater(6));
    assert_eq!(next.inventory.slots[35], stack(DRINK, 64));
}

#[test]
fn requires_a_positive_bounded_batch_and_enough_live_stock() {
    let initial = bag();
    for servings in [0, 65, u32::MAX] {
        assert_eq!(
            run(CollectWater { servings }, &initial, DrinkingWater(64)),
            Err(InvalidServings)
        );
    }
    let request = CollectWater { servings: 2 };
    for n in [0, 1] {
        assert_eq!(
            run(request, &initial, DrinkingWater(n)),
            Err(InsufficientWater)
        );
    }
    assert_eq!(
        run(request, &initial, DrinkingWater(3))
            .unwrap()
            .change
            .utility(),
        DrinkingWater(1)
    );
}

#[test]
fn rejects_missing_wrong_or_corrupt_device_inventory() {
    let initial = bag();
    for (request, wrong, corrupt) in [
        (
            LoadFuel { slot: 0 },
            DrinkingWater(0),
            Fuel(GENERATOR_CAPACITY_MILLIJOULES + 1),
        ),
        (CollectWater { servings: 1 }, Fuel(0), DrinkingWater(65)),
    ] {
        for utility in [None, Some(wrong), Some(corrupt)] {
            assert_eq!(
                request.apply(&ITEMS, &initial, 17, utility),
                Err(InvalidUtilityInventory)
            );
        }
    }
}

#[test]
fn replay_after_emptying_slot_or_stock_and_revision_overflow_are_rejected() {
    let mut initial = bag();
    initial.slots[0] = stack("exa:wood", 1);
    initial.revision = i64::MAX as u64 - 1;
    for (request, stock) in [
        (LoadFuel { slot: 0 }, Fuel(0)),
        (CollectWater { servings: 1 }, DrinkingWater(1)),
    ] {
        let next = run(request, &initial, stock).unwrap();
        assert_eq!(next.inventory.revision, i64::MAX as u64);
        assert_eq!(
            request.apply(
                &ITEMS,
                &next.inventory,
                initial.revision,
                Some(next.change.utility())
            ),
            Err(Inventory(CraftError::RevisionMismatch))
        );
        let mut exhausted = initial.clone();
        exhausted.revision = i64::MAX as u64;
        assert_eq!(
            run(request, &exhausted, stock),
            Err(Inventory(CraftError::RevisionExhausted))
        );
    }
}

#[test]
fn rejects_malformed_bags_and_duplicate_instances_before_settlement() {
    let mut initial = bag();
    initial.slots[35] = initial.slots[8].clone();
    for (request, stock) in [
        (LoadFuel { slot: 0 }, Fuel(0)),
        (CollectWater { servings: 1 }, DrinkingWater(1)),
    ] {
        assert_eq!(
            run(request, &initial, stock),
            Err(Inventory(CraftError::DuplicateUuid))
        );
    }
    initial.slots.pop();
    assert_eq!(
        run(LoadFuel { slot: 35 }, &initial, Fuel(0)),
        Err(Inventory(CraftError::InvalidInventory))
    );
}
