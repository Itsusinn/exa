//! Test-only recipes against the embedded item catalog and real settlement.
use exa_model::{
    item::{ItemInstance, ItemRegistry, BANDAGE, CROWBAR, ITEM_STACK_LIMIT},
    recipe::{
        ItemAmount, RecipeDefinition, RecipeOperation, RecipeOutput, RecipeRegistry,
        ToolRequirement,
    },
};
use exa_protocol::{InventoryEntry, PlayerInventory, INVENTORY_SLOTS};
use exa_server::items::registry;
use exa_simulation::crafting::{apply, Craft, CraftError, ToolAction, ToolChange};
use serde_json::json;

const STONE: &str = "exa:stone";
const CAPACITY: u32 = INVENTORY_SLOTS as u32 * ITEM_STACK_LIMIT;

fn amount(id: &str, quantity: u32) -> ItemAmount {
    ItemAmount {
        item_id: id.into(),
        quantity,
    }
}

fn ordinary(id: &str, quantity: u32) -> RecipeOutput {
    RecipeOutput::Ordinary(amount(id, quantity))
}

fn new_tool(id: &str) -> RecipeOutput {
    RecipeOutput::NewTool { item_id: id.into() }
}

fn tool(id: &str, wear: u32) -> ToolRequirement {
    ToolRequirement {
        item_id: id.into(),
        wear,
    }
}

fn craft(outputs: Vec<RecipeOutput>) -> RecipeDefinition {
    RecipeDefinition {
        id: "exa:test_craft".into(),
        materials: vec![amount(STONE, 1)],
        tools: vec![],
        operation: RecipeOperation::Craft { outputs },
    }
}

fn dismantle(target: &str, outputs: Vec<RecipeOutput>) -> RecipeDefinition {
    RecipeDefinition {
        id: "exa:test_dismantle".into(),
        materials: vec![],
        tools: vec![],
        operation: RecipeOperation::Dismantle {
            target: target.into(),
            outputs,
        },
    }
}

fn repair(target: &str, restore: u32) -> RecipeDefinition {
    RecipeDefinition {
        id: "exa:test_repair".into(),
        materials: vec![amount(STONE, 1)],
        tools: vec![],
        operation: RecipeOperation::Repair {
            target: target.into(),
            restore,
        },
    }
}

fn catalog(rows: Vec<RecipeDefinition>) -> Result<RecipeRegistry, String> {
    RecipeRegistry::new(registry().unwrap(), rows)
}

fn reject(row: RecipeDefinition) {
    let id = row.id.clone();
    let error = catalog(vec![row]).unwrap_err();
    assert!(error.contains(&id), "{error}");
}

#[test]
fn stable_lookup_and_round_trips_rebuild_against_real_items() {
    let mut make = craft(vec![ordinary(BANDAGE, 65), new_tool(CROWBAR)]);
    make.tools.push(tool(CROWBAR, 2));
    let mut rows = vec![
        repair(CROWBAR, 1),
        dismantle("exa:furniture/chair", vec![ordinary(STONE, 1)]),
        make.clone(),
    ];
    let table = catalog(rows.clone()).unwrap();
    rows.reverse();
    assert_eq!(catalog(rows.clone()).unwrap(), table);
    assert_eq!(table.get("exa:test_craft"), Some(&make));
    assert_eq!(table.get(CROWBAR), None);
    assert_eq!(
        table.iter().collect::<Vec<_>>(),
        rows.iter().collect::<Vec<_>>()
    );
    let json = serde_json::to_vec(&table).unwrap();
    let packed = rmp_serde::to_vec(&table).unwrap();
    for decoded in [
        serde_json::from_slice(&json).unwrap(),
        rmp_serde::from_slice(&packed).unwrap(),
    ] {
        assert_eq!(catalog(decoded).unwrap(), table);
    }
    let invalid = vec![repair("exa:unknown", 1)];
    let json = serde_json::to_vec(&invalid).unwrap();
    let packed = rmp_serde::to_vec(&invalid).unwrap();
    for decoded in [
        serde_json::from_slice(&json).unwrap(),
        rmp_serde::from_slice(&packed).unwrap(),
    ] {
        assert!(catalog(decoded).unwrap_err().contains("exa:unknown"));
    }
}

#[test]
fn recipe_keys_are_unique_canonical_and_bounded() {
    let mut row = repair(CROWBAR, 1);
    assert!(catalog(vec![row.clone(), row.clone()])
        .unwrap_err()
        .contains("duplicate"));
    for id in [
        "",
        "exa:",
        "exa:Bad",
        "test",
        "legacy:test",
        "exa:x y",
        "exa:a/b",
    ] {
        row.id = id.into();
        reject(row.clone());
    }
    row.id = format!("exa:{}", "a".repeat(60));
    catalog(vec![row.clone()]).unwrap();
    row.id.push('b');
    reject(row.clone());
    let rows = (0..1025)
        .map(|n| RecipeDefinition {
            id: format!("exa:test_{n}"),
            ..row.clone()
        })
        .collect();
    assert!(catalog(rows).unwrap_err().contains("too many"));
}

#[test]
fn schema_excludes_runtime_data_and_mismatched_operations() {
    let mut invalid = Vec::new();
    let mut make = craft(vec![new_tool(CROWBAR)]);
    make.tools.push(tool(CROWBAR, 1));
    let make = json!(make);
    for field in ["revision", "slot", "uuid", "instance"] {
        let mut row = make.clone();
        row[field] = json!(1);
        invalid.push(row);
    }
    for (path, field) in [
        ("/materials/0", "instance"),
        ("/tools/0", "slot"),
        ("/operation/craft", "target"),
        ("/operation/craft/outputs/0/new_tool", "uuid"),
        ("/operation/craft/outputs/0/new_tool", "durability"),
        ("/operation/craft/outputs/0/new_tool", "quantity"),
    ] {
        let mut row = make.clone();
        row.pointer_mut(path).unwrap()[field] = json!(1);
        invalid.push(row);
    }
    for operation in [
        json!({"repair": {"target": CROWBAR, "restore": 1, "outputs": []}}),
        json!({"dismantle": {"outputs": [ordinary(STONE, 1)]}}),
        json!({"repair": {"restore": 1}}),
        json!({"craft": {"outputs": [], "restore": 1}}),
        json!({"unknown": {}}),
    ] {
        let mut row = make.clone();
        row["operation"] = operation;
        invalid.push(row);
    }
    for row in invalid {
        assert!(
            serde_json::from_value::<RecipeDefinition>(row.clone()).is_err(),
            "{row}"
        );
        let bytes = rmp_serde::to_vec_named(&row).unwrap();
        assert!(
            rmp_serde::from_slice::<RecipeDefinition>(&bytes).is_err(),
            "{row}"
        );
    }
}

#[test]
fn every_position_requires_the_exact_item_key_and_kind() {
    let base = craft(vec![ordinary(BANDAGE, 1)]);
    for id in ["exa:unknown", "石块", "legacy:exa:stone", "game:stone"] {
        reject(RecipeDefinition {
            materials: vec![amount(id, 1)],
            ..base.clone()
        });
        reject(RecipeDefinition {
            tools: vec![tool(id, 1)],
            ..base.clone()
        });
        reject(dismantle(id, vec![ordinary(STONE, 1)]));
        reject(repair(id, 1));
        reject(craft(vec![ordinary(id, 1)]));
        reject(craft(vec![new_tool(id)]));
    }
    reject(RecipeDefinition {
        materials: vec![amount(CROWBAR, 1)],
        ..base.clone()
    });
    reject(RecipeDefinition {
        tools: vec![tool(STONE, 1)],
        ..base
    });
    reject(repair(STONE, 1));
    reject(craft(vec![ordinary(CROWBAR, 1)]));
    reject(craft(vec![new_tool(BANDAGE)]));
}

#[test]
fn no_free_craft_or_repair_and_no_empty_products() {
    for mut row in [craft(vec![new_tool(CROWBAR)]), repair(CROWBAR, 1)] {
        row.materials.clear();
        reject(row.clone());
        row.tools.push(tool(CROWBAR, 1));
        reject(row);
    }
    reject(craft(vec![]));
    reject(dismantle(CROWBAR, vec![]));
    catalog(vec![dismantle(CROWBAR, vec![ordinary(STONE, 1)])]).unwrap();
}

#[test]
fn wear_can_break_but_repair_must_start_from_a_live_tool() {
    let max = registry()
        .unwrap()
        .get(CROWBAR)
        .unwrap()
        .durability_max
        .unwrap();
    let mut make = craft(vec![ordinary(BANDAGE, 1)]);
    make.tools.push(tool(CROWBAR, max));
    catalog(vec![make.clone(), repair(CROWBAR, max - 1)]).unwrap();
    for n in [0, max + 1, u32::MAX] {
        make.tools[0].wear = n;
        reject(make.clone());
        reject(repair(CROWBAR, n));
    }
    reject(repair(CROWBAR, max));
}

#[test]
fn zero_overflow_and_oversized_lists_fail_before_settlement() {
    let base = craft(vec![ordinary(BANDAGE, 1)]);
    for n in [0, CAPACITY, u32::MAX] {
        reject(RecipeDefinition {
            materials: vec![amount(STONE, 1), amount(STONE, n)],
            ..base.clone()
        });
        reject(craft(vec![ordinary(STONE, n), ordinary(STONE, 1)]));
    }
    reject(craft(vec![ordinary(STONE, u32::MAX)]));
    reject(RecipeDefinition {
        tools: vec![tool(CROWBAR, 1); INVENTORY_SLOTS + 1],
        ..base.clone()
    });
    reject(RecipeDefinition {
        materials: vec![amount(STONE, 1); CAPACITY as usize + 1],
        ..base
    });
    reject(craft(vec![ordinary(BANDAGE, 1); CAPACITY as usize + 1]));
}

#[test]
fn count_minimum_slots_per_id_on_each_side_of_the_transaction() {
    let mut row = dismantle(STONE, vec![ordinary(BANDAGE, CAPACITY)]);
    row.materials = vec![amount(STONE, CAPACITY - 1)];
    catalog(vec![row.clone()]).unwrap();
    row.materials.push(amount(STONE, 1));
    reject(row);

    let mut row = repair(CROWBAR, 1);
    row.tools = vec![tool(CROWBAR, 1); INVENTORY_SLOTS - 2];
    catalog(vec![row.clone()]).unwrap();
    row.tools.push(tool(CROWBAR, 1));
    reject(row);

    let mut row = craft(vec![new_tool(CROWBAR); INVENTORY_SLOTS]);
    row.tools.push(tool(CROWBAR, 1)); // May break and free its slot.
    catalog(vec![row]).unwrap();
    reject(craft(vec![new_tool(CROWBAR); INVENTORY_SLOTS + 1]));
    reject(craft(vec![
        ordinary(STONE, CAPACITY - 1),
        new_tool(CROWBAR),
    ]));
    reject(craft(vec![
        ordinary(STONE, CAPACITY - 1),
        ordinary(BANDAGE, 1),
    ]));
    catalog(vec![RecipeDefinition {
        materials: vec![amount(STONE, 1); CAPACITY as usize],
        ..craft(vec![ordinary(BANDAGE, 1); CAPACITY as usize])
    }])
    .unwrap();
}

#[test]
fn revalidation_honors_the_supplied_item_limits() {
    let mut defs: Vec<_> = registry().unwrap().iter().cloned().collect();
    let row = craft(vec![ordinary(BANDAGE, 2 * INVENTORY_SLOTS as u32 + 1)]);
    catalog(vec![row.clone()]).unwrap();
    defs.iter_mut()
        .find(|d| d.id == BANDAGE)
        .unwrap()
        .stack_limit = 2;
    let smaller = ItemRegistry::try_from(defs).unwrap();
    assert!(RecipeRegistry::new(&smaller, vec![row]).is_err());
}

#[test]
fn a_tool_without_a_durability_limit_cannot_enter_either_category() {
    let mut defs: Vec<_> = registry().unwrap().iter().cloned().collect();
    let id = "exa:supplies";
    defs.iter_mut().find(|d| d.id == id).unwrap().kind = exa_model::item::ItemKind::Tool;
    let items = ItemRegistry::try_from(defs).unwrap();
    for row in [
        craft(vec![ordinary(id, 1)]),
        craft(vec![new_tool(id)]),
        dismantle(id, vec![ordinary(STONE, 1)]),
        repair(id, 1),
    ] {
        assert!(RecipeRegistry::new(&items, vec![row])
            .unwrap_err()
            .contains(id));
    }
}

fn stack(amount: &ItemAmount) -> InventoryEntry {
    InventoryEntry {
        item_id: amount.item_id.clone(),
        quantity: amount.quantity,
        instance: None,
    }
}

#[test]
fn caller_binds_instances_and_revision_for_real_inventory_changes() {
    let items = registry().unwrap();
    let mut make = craft(vec![ordinary(BANDAGE, 65), new_tool(CROWBAR)]);
    make.tools.push(tool(CROWBAR, 2));
    let mut fix = repair(CROWBAR, 2);
    fix.materials = vec![amount(BANDAGE, 1)];
    let table = catalog(vec![
        make,
        fix,
        dismantle(CROWBAR, vec![ordinary(STONE, 2)]),
    ])
    .unwrap();
    let make = table.get("exa:test_craft").unwrap();
    let RecipeOperation::Craft { outputs } = &make.operation else {
        panic!()
    };
    let [RecipeOutput::Ordinary(product), RecipeOutput::NewTool { item_id }] = outputs.as_slice()
    else {
        panic!()
    };
    let old = ItemInstance {
        uuid: [1; 16],
        durability: 3,
    };
    let fresh = ItemInstance {
        uuid: [2; 16],
        durability: items.get(item_id).unwrap().durability_max.unwrap(),
    };
    let mut bag = PlayerInventory {
        revision: 9,
        ..Default::default()
    };
    bag.slots[0] = Some(stack(&amount(STONE, 1)));
    bag.slots[1] = Some(InventoryEntry {
        instance: Some(old),
        ..stack(&amount(CROWBAR, 1))
    });
    let required = &make.tools[0];
    let plan = Craft {
        materials: &[stack(&make.materials[0])],
        tools: &[ToolChange {
            slot: 1,
            item_id: &required.item_id,
            original: old,
            action: ToolAction::Wear(required.wear),
        }],
        outputs: &[
            stack(product),
            InventoryEntry {
                instance: Some(fresh),
                ..stack(&amount(item_id, 1))
            },
        ],
        ..Default::default()
    };
    assert_eq!(
        apply(items, &bag, 8, plan),
        Err(CraftError::RevisionMismatch)
    );
    let mut full = bag.clone();
    full.slots[2..].fill(Some(stack(&amount(STONE, 1))));
    assert_eq!(apply(items, &full, 9, plan), Err(CraftError::NoSpace));
    let mut reused = plan.outputs.to_vec();
    reused[1].instance.as_mut().unwrap().uuid = old.uuid;
    assert_eq!(
        apply(
            items,
            &bag,
            9,
            Craft {
                outputs: &reused,
                ..plan
            }
        ),
        Err(CraftError::DuplicateUuid)
    );
    let made = apply(items, &bag, 9, plan).unwrap();
    assert_eq!(made.revision, 10);
    assert_eq!(made.slots[0], Some(stack(&amount(BANDAGE, 64))));
    assert_eq!(made.slots[2], Some(stack(&amount(BANDAGE, 1))));
    assert_eq!(made.slots[3].as_ref().unwrap().instance, Some(fresh));
    let worn = made.slots[1].as_ref().unwrap().instance.unwrap();
    assert_eq!(
        worn,
        ItemInstance {
            durability: 1,
            ..old
        }
    );

    let fix = table.get("exa:test_repair").unwrap();
    let RecipeOperation::Repair { target, restore } = &fix.operation else {
        panic!()
    };
    let fixed = apply(
        items,
        &made,
        10,
        Craft {
            materials: &[stack(&fix.materials[0])],
            tools: &[ToolChange {
                slot: 1,
                item_id: target,
                original: worn,
                action: ToolAction::Repair(*restore),
            }],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(fixed.slots[1], bag.slots[1]);
    assert_eq!(fixed.slots[0], Some(stack(&amount(BANDAGE, 63))));

    let take = table.get("exa:test_dismantle").unwrap();
    let RecipeOperation::Dismantle { target, outputs } = &take.operation else {
        panic!()
    };
    let RecipeOutput::Ordinary(recovered) = &outputs[0] else {
        panic!()
    };
    let consumed = InventoryEntry {
        instance: Some(old),
        ..stack(&amount(target, 1))
    };
    let result = apply(
        items,
        &fixed,
        11,
        Craft {
            target: Some((1, &consumed)),
            outputs: &[stack(recovered)],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(result.revision, 12);
    assert_eq!(result.slots[1], Some(stack(&amount(STONE, 2))));
    assert_eq!(result.slots[3], made.slots[3]);
}
