use super::*;
use exa_model::{
    block::{AIR, BLOCK_IDS, WATER},
    furniture::inventory_block,
    item::{
        ItemDefinition, ItemKind, UseEffect, BANDAGE, BERRIES, CROWBAR, DRINK, FIELD_SUPPLIES,
        RATION,
    },
    EquipmentKind,
};
use std::sync::LazyLock;

const STONE: &str = "exa:stone";
const WOOD: &str = "exa:wood";
const OTHER_TOOL: &str = "exa:other_tool";

// Exercise the production registry and its indexes with a deliberately small
// bandage stack and a second durable tool. No server or JSON loader dependency.
pub(super) static REGISTRY: LazyLock<ItemRegistry> = LazyLock::new(|| {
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
        ItemDefinition {
            stack_limit: 4,
            ..row(BANDAGE, ItemKind::Supply)
        },
    ];
    for (i, key) in BLOCK_IDS.into_iter().enumerate() {
        let block = i as u8;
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
                UseEffect::Water(1)
            } else {
                UseEffect::Food(1)
            }),
            ..row(id, ItemKind::Supply)
        });
    }
    for id in [CROWBAR, OTHER_TOOL] {
        rows.push(ItemDefinition {
            stack_limit: 1,
            durability_max: Some(60),
            ..row(id, ItemKind::Tool)
        });
    }
    ItemRegistry::try_from(rows).unwrap()
});

pub(super) fn stack(id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: id.into(),
        quantity,
        instance: None,
    }
}

fn instance(id: u8, durability: u32) -> ItemInstance {
    ItemInstance {
        uuid: [id; 16],
        durability,
    }
}

fn tool(id: u8, durability: u32) -> InventoryEntry {
    InventoryEntry {
        instance: Some(instance(id, durability)),
        ..stack(CROWBAR, 1)
    }
}

fn change(slot: u8, id: u8, durability: u32, action: ToolAction) -> ToolChange<'static> {
    ToolChange {
        slot,
        item_id: CROWBAR,
        original: instance(id, durability),
        action,
    }
}

fn run(bag: &PlayerInventory, craft: Craft<'_>) -> Result<PlayerInventory, CraftError> {
    let before = bag.clone();
    let result = apply(&REGISTRY, bag, bag.revision, craft);
    assert_eq!(*bag, before);
    result
}

#[test]
fn repeated_materials_drain_in_slot_order_and_keep_inert_keys_and_selection() {
    let mut bag = PlayerInventory {
        selected: 8,
        revision: 42,
        ..Default::default()
    };
    bag.slots[0] = Some(stack("legacy:exa:stone", 64));
    bag.slots[1] = Some(stack(STONE, 60));
    bag.slots[2] = Some(stack("exa:retired", 4));
    bag.slots[9] = Some(stack(STONE, 10));
    bag.slots[35] = Some(stack(STONE, 5));
    let craft = Craft {
        materials: &[stack(STONE, 65), stack(STONE, 6)],
        ..Default::default()
    };
    let mut expected = bag.clone();
    expected.slots[1] = None;
    expected.slots[9] = None;
    expected.slots[35] = Some(stack(STONE, 4));
    expected.revision = 43;
    assert_eq!(run(&bag, craft), Ok(expected));
    let short = Craft {
        materials: &[stack(STONE, 65), stack(STONE, 11)],
        outputs: &[stack(STONE, 1)],
        ..Default::default()
    };
    assert_eq!(run(&bag, short), Err(CraftError::MissingMaterial));
}

#[test]
fn target_is_taken_from_its_slot_first_and_never_counted_twice() {
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(stack(WOOD, 2));
    bag.slots[8] = Some(stack(WOOD, 2));
    let craft = Craft {
        target: Some((8, &stack(WOOD, 1))),
        materials: &[stack(WOOD, 1)],
        ..Default::default()
    };
    let next = run(&bag, craft).unwrap();
    assert_eq!(next.slots[0], Some(stack(WOOD, 1)));
    assert_eq!(next.slots[8], Some(stack(WOOD, 1)));
    let exact = Craft {
        materials: &[stack(WOOD, 3)],
        ..craft
    };
    assert!(run(&bag, exact).unwrap().is_empty());
    let short = Craft {
        materials: &[stack(WOOD, 4)],
        ..craft
    };
    assert_eq!(run(&bag, short), Err(CraftError::MissingMaterial));
    for wrong in [stack(WOOD, 3), stack(STONE, 1)] {
        let swapped = Craft {
            target: Some((8, &wrong)),
            ..craft
        };
        assert_eq!(run(&bag, swapped), Err(CraftError::TargetChanged));
    }
}

#[test]
fn full_bag_reuses_consumed_and_broken_slots_after_merging_or_rolls_back_last_output() {
    let mut bag = PlayerInventory::default();
    bag.slots.fill(Some(stack(STONE, 64)));
    bag.slots[3] = Some(stack(WOOD, 1));
    bag.slots[8] = Some(tool(1, 2));
    bag.slots[15] = Some(stack(BANDAGE, 3));
    let craft = Craft {
        materials: &[stack(WOOD, 1)],
        tools: &[change(8, 1, 2, ToolAction::Wear(2))],
        outputs: &[tool(2, 60), stack(BANDAGE, 5)],
        ..Default::default()
    };
    let mut expected = bag.clone();
    expected.slots[3] = Some(tool(2, 60));
    expected.slots[8] = Some(stack(BANDAGE, 4));
    expected.slots[15] = Some(stack(BANDAGE, 4));
    expected.revision = 1;
    assert_eq!(run(&bag, craft), Ok(expected));
    let overflow = Craft {
        outputs: &[tool(2, 60), stack(BANDAGE, 6)],
        ..craft
    };
    assert_eq!(run(&bag, overflow), Err(CraftError::NoSpace));
}

#[test]
fn dismantling_binds_the_original_tool_and_yields_multiple_ordinary_stacks() {
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(tool(1, 5));
    bag.slots[1] = Some(tool(2, 5));
    let craft = Craft {
        target: Some((1, &tool(2, 5))),
        outputs: &[stack(BANDAGE, 7), stack(WOOD, 1)],
        ..Default::default()
    };
    let next = run(&bag, craft).unwrap();
    assert_eq!(next.slots[0], bag.slots[0]);
    assert_eq!(next.slots[1], Some(stack(BANDAGE, 4)));
    assert_eq!(next.slots[2], Some(stack(BANDAGE, 3)));
    assert_eq!(next.slots[3], Some(stack(WOOD, 1)));
    for wrong in [tool(1, 5), tool(2, 6), stack(CROWBAR, 1)] {
        let swapped = Craft {
            target: Some((1, &wrong)),
            ..craft
        };
        assert_eq!(run(&bag, swapped), Err(CraftError::TargetChanged));
    }
    let conflict = Craft {
        tools: &[change(1, 2, 5, ToolAction::Wear(1))],
        ..craft
    };
    assert_eq!(run(&bag, conflict), Err(CraftError::SlotConflict));
}

#[test]
fn wear_and_repair_bind_slot_id_uuid_and_durability_once() {
    let mut bag = PlayerInventory::default();
    bag.slots[2] = Some(tool(1, 5));
    bag.slots[3] = Some(tool(2, 5));
    let wear = change(2, 1, 5, ToolAction::Wear(4));
    let repair = change(3, 2, 5, ToolAction::Repair(55));
    let craft = Craft {
        tools: &[wear, repair],
        ..Default::default()
    };
    let next = run(&bag, craft).unwrap();
    assert_eq!(next.slots[2], Some(tool(1, 1)));
    assert_eq!(next.slots[3], Some(tool(2, 60)));
    assert_eq!(next.revision, 1);
    for wrong in [
        ToolChange { slot: 3, ..wear },
        ToolChange {
            item_id: OTHER_TOOL,
            ..wear
        },
        ToolChange {
            original: instance(3, 5),
            ..wear
        },
        ToolChange {
            original: instance(1, 4),
            ..wear
        },
    ] {
        assert_eq!(
            run(
                &bag,
                Craft {
                    tools: &[wrong],
                    ..craft
                }
            ),
            Err(CraftError::ToolChanged)
        );
    }
    let chained = Craft {
        tools: &[wear, change(2, 1, 1, ToolAction::Repair(4))],
        ..craft
    };
    assert_eq!(run(&bag, chained), Err(CraftError::SlotConflict));
}

#[test]
fn rejects_excess_or_zero_tool_changes() {
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(tool(1, 59));
    for (action, error) in [
        (ToolAction::Wear(60), CraftError::InvalidDurability),
        (ToolAction::Repair(2), CraftError::InvalidDurability),
        (ToolAction::Repair(u32::MAX), CraftError::InvalidDurability),
        (ToolAction::Wear(0), CraftError::InvalidQuantity),
        (ToolAction::Repair(0), CraftError::InvalidQuantity),
    ] {
        let craft = Craft {
            tools: &[change(0, 1, 59, action)],
            ..Default::default()
        };
        assert_eq!(run(&bag, craft), Err(error));
    }
}

#[test]
fn uuid_conflicts_include_destroyed_tools_and_other_outputs() {
    let mut bag = PlayerInventory::default();
    bag.slots[5] = Some(tool(1, 1));
    let craft = Craft {
        tools: &[change(5, 1, 1, ToolAction::Wear(1))],
        outputs: &[tool(1, 60)],
        ..Default::default()
    };
    assert_eq!(run(&bag, craft), Err(CraftError::DuplicateUuid));
    let duplicate = Craft {
        outputs: &[tool(2, 60), tool(2, 2)],
        ..craft
    };
    assert_eq!(run(&bag, duplicate), Err(CraftError::DuplicateUuid));
    bag.slots[6] = Some(tool(1, 2));
    let fresh = Craft {
        outputs: &[tool(3, 60)],
        ..craft
    };
    assert_eq!(run(&bag, fresh), Err(CraftError::DuplicateUuid));
}

#[test]
fn invalid_tools_cannot_enter_the_bag_or_count_as_loose_material() {
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(tool(1, 1));
    for bad in [
        stack(CROWBAR, 1),
        tool(1, 1),
        InventoryEntry {
            instance: Some(instance(2, 3)),
            ..stack(WOOD, 1)
        },
    ] {
        let craft = Craft {
            materials: &[bad],
            ..Default::default()
        };
        assert_eq!(run(&bag, craft), Err(CraftError::InvalidInstance));
    }
    for (bad, error) in [
        (tool(0, 60), CraftError::InvalidInstance),
        (tool(2, 0), CraftError::InvalidDurability),
        (tool(2, 61), CraftError::InvalidDurability),
        (stack(CROWBAR, 1), CraftError::InvalidInstance),
        (
            InventoryEntry {
                quantity: 2,
                ..tool(2, 60)
            },
            CraftError::InvalidInstance,
        ),
        (
            InventoryEntry {
                instance: Some(instance(2, 3)),
                ..stack(WOOD, 1)
            },
            CraftError::InvalidInstance,
        ),
    ] {
        let craft = Craft {
            target: Some((0, &tool(1, 1))),
            outputs: &[bad],
            ..Default::default()
        };
        assert_eq!(run(&bag, craft), Err(error));
    }
}

#[test]
fn version_replay_and_exhaustion_are_rejected() {
    let mut bag = PlayerInventory {
        revision: i64::MAX as u64 - 1,
        ..Default::default()
    };
    bag.slots[0] = Some(stack(WOOD, 2));
    let craft = Craft {
        materials: &[stack(WOOD, 1)],
        ..Default::default()
    };
    let next = run(&bag, craft).unwrap();
    assert_eq!(next.revision, i64::MAX as u64);
    assert_eq!(
        apply(&REGISTRY, &next, bag.revision, craft),
        Err(CraftError::RevisionMismatch)
    );
    assert_eq!(run(&next, craft), Err(CraftError::RevisionExhausted));
    bag.revision = u64::MAX;
    assert_eq!(run(&bag, craft), Err(CraftError::RevisionExhausted));
}

#[test]
fn validates_all_plan_sources_and_sizes() {
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(stack(WOOD, 2));
    for (id, n, error) in [
        ("legacy:exa:wood", 1, CraftError::UnknownItem),
        ("exa:retired", 1, CraftError::UnknownItem),
        (WOOD, 0, CraftError::InvalidQuantity),
        (WOOD, u32::MAX, CraftError::InvalidQuantity),
    ] {
        let rows = [stack(id, n)];
        for craft in [
            Craft {
                target: Some((0, &rows[0])),
                ..Default::default()
            },
            Craft {
                materials: &rows,
                ..Default::default()
            },
            Craft {
                outputs: &rows,
                ..Default::default()
            },
        ] {
            assert_eq!(run(&bag, craft), Err(error));
        }
    }
    let bad_target = Craft {
        target: Some((36, &stack(WOOD, 1))),
        ..Default::default()
    };
    let bad_tool = Craft {
        tools: &[change(u8::MAX, 1, 1, ToolAction::Wear(1))],
        ..Default::default()
    };
    for craft in [bad_target, bad_tool] {
        assert_eq!(run(&bag, craft), Err(CraftError::InvalidSlot));
    }
    let oversized = vec![stack(WOOD, 1); MAX_ROWS + 1];
    for craft in [
        Craft::default(),
        Craft {
            materials: &oversized,
            ..Default::default()
        },
        Craft {
            outputs: &oversized,
            ..Default::default()
        },
    ] {
        assert_eq!(run(&bag, craft), Err(CraftError::InvalidPlan));
    }
}

#[test]
fn rejects_bad_inventory_before_copying_or_spending() {
    let mut bag = PlayerInventory::default();
    let craft = Craft {
        outputs: &[stack(WOOD, 1)],
        ..Default::default()
    };
    for invalid in [stack(WOOD, 0), stack(BANDAGE, 5), stack("legacy:", 1)] {
        bag.slots[0] = Some(invalid);
        assert_eq!(run(&bag, craft), Err(CraftError::InvalidInventory));
    }
    bag.slots[0] = Some(tool(1, 0));
    assert_eq!(run(&bag, craft), Err(CraftError::InvalidDurability));
    bag.slots[0] = None;
    bag.selected = HOTBAR_SLOTS as u8;
    assert_eq!(run(&bag, craft), Err(CraftError::InvalidInventory));
    bag.selected = 0;
    bag.slots.pop();
    assert_eq!(run(&bag, craft), Err(CraftError::InvalidInventory));
}
