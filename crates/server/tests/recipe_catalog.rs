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
use exa_simulation::crafting::{CraftError, RecipeRequest};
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

fn crowbar_max() -> u32 {
    registry()
        .unwrap()
        .get(CROWBAR)
        .unwrap()
        .durability_max
        .unwrap()
}

#[test]
fn wear_can_break_but_repair_must_start_from_a_live_tool() {
    let max = crowbar_max();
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

fn stack(id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: id.into(),
        quantity,
        instance: None,
    }
}

fn crowbar(uuid: [u8; 16], durability: u32) -> InventoryEntry {
    InventoryEntry {
        instance: Some(ItemInstance { uuid, durability }),
        ..stack(CROWBAR, 1)
    }
}

fn request(recipe_id: &str, expected_revision: u64, target_slot: Option<u8>) -> RecipeRequest<'_> {
    RecipeRequest {
        recipe_id,
        expected_revision,
        target_slot,
    }
}

// Compare the public paths with valid authority-supplied identities, including
// on rejection. Invalid identity supplies are tested separately.
fn check(
    table: &RecipeRegistry,
    bag: &PlayerInventory,
    request: RecipeRequest<'_>,
    ids: &[[u8; 16]],
) -> Result<PlayerInventory, CraftError> {
    let before = bag.clone();
    let items = registry().unwrap();
    let preview = request.preview(items, table, bag);
    let result = request.apply(items, table, bag, ids);
    assert_eq!(preview, result.as_ref().map(|_| ()).map_err(|e| *e));
    assert_eq!(bag, &before);
    result
}

#[test]
fn recipe_binds_instances_and_revision_for_real_inventory_changes() {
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
    let mut bag = PlayerInventory {
        revision: 9,
        ..Default::default()
    };
    bag.slots[0] = Some(stack(STONE, 1));
    bag.slots[1] = Some(crowbar([1; 16], 3));
    let make = request("exa:test_craft", 9, None);
    let ids = [[2; 16]];
    assert_eq!(
        check(
            &table,
            &bag,
            RecipeRequest {
                expected_revision: 8,
                ..make
            },
            &ids
        ),
        Err(CraftError::RevisionMismatch)
    );
    let mut full = bag.clone();
    full.slots[2..].fill(Some(stack(STONE, 1)));
    assert_eq!(check(&table, &full, make, &ids), Err(CraftError::NoSpace));
    assert_eq!(
        make.apply(items, &table, &bag, &[[1; 16]]),
        Err(CraftError::DuplicateUuid)
    );
    let made = check(&table, &bag, make, &ids).unwrap();
    assert_eq!(made.revision, 10);
    assert_eq!(made.slots[0], Some(stack(BANDAGE, 64)));
    assert_eq!(made.slots[1], Some(crowbar([1; 16], 1)));
    assert_eq!(made.slots[2], Some(stack(BANDAGE, 1)));
    assert_eq!(made.slots[3], Some(crowbar(ids[0], crowbar_max())));

    let fix = request("exa:test_repair", 10, Some(1));
    let fixed = check(&table, &made, fix, &[]).unwrap();
    assert_eq!(fixed.slots[1], bag.slots[1]);
    assert_eq!(fixed.slots[0], Some(stack(BANDAGE, 63)));

    let take = request("exa:test_dismantle", 11, Some(1));
    let result = check(&table, &fixed, take, &[]).unwrap();
    assert_eq!(result.revision, 12);
    assert_eq!(result.slots[1], Some(stack(STONE, 2)));
    assert_eq!(result.slots[3], made.slots[3]);
}

#[test]
fn recipe_and_target_must_match_the_snapshot() {
    let table = catalog(vec![
        craft(vec![ordinary(BANDAGE, 1)]),
        repair(CROWBAR, 2),
        dismantle(CROWBAR, vec![ordinary(STONE, 1)]),
    ])
    .unwrap();
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(stack(STONE, 2));
    bag.slots[1] = Some(crowbar([1; 16], crowbar_max() - 1));
    for id in ["exa:test_repair", "exa:test_dismantle"] {
        for (slot, error) in [
            (None, CraftError::InvalidTarget),
            (Some(0), CraftError::TargetChanged),
            (Some(2), CraftError::TargetChanged),
            (Some(u8::MAX), CraftError::InvalidSlot),
        ] {
            assert_eq!(check(&table, &bag, request(id, 0, slot), &[]), Err(error));
        }
    }
    for (req, error) in [
        (request("exa:unknown", 0, None), CraftError::UnknownRecipe),
        (
            request("exa:test_craft", 0, Some(0)),
            CraftError::InvalidTarget,
        ),
        (
            request("exa:test_repair", 0, Some(1)),
            CraftError::InvalidDurability,
        ),
        (
            request("exa:test_dismantle", 1, Some(2)),
            CraftError::RevisionMismatch,
        ),
    ] {
        assert_eq!(check(&table, &bag, req, &[]), Err(error));
    }
    bag.revision = i64::MAX as u64 - 1;
    let make = request("exa:test_craft", bag.revision, None);
    let last = check(&table, &bag, make, &[]).unwrap();
    assert_eq!(last.revision, i64::MAX as u64);
    assert_eq!(
        check(&table, &last, make, &[]),
        Err(CraftError::RevisionMismatch)
    );
    let exhausted = request("exa:test_craft", last.revision, None);
    assert_eq!(
        check(&table, &last, exhausted, &[]),
        Err(CraftError::RevisionExhausted)
    );
    bag.slots.pop();
    assert_eq!(
        check(&table, &bag, make, &[]),
        Err(CraftError::InvalidInventory)
    );
}

#[test]
fn dismantle_consumes_one_selected_unit_then_repeated_materials_across_slots() {
    let mut row = dismantle(STONE, vec![ordinary(BANDAGE, 1)]);
    row.materials = vec![amount(STONE, 2), amount(STONE, 1)];
    let table = catalog(vec![row]).unwrap();
    let mut bag = PlayerInventory {
        selected: 8,
        ..Default::default()
    };
    bag.slots[0] = Some(stack("legacy:exa:stone", 5));
    bag.slots[1] = Some(stack(STONE, 1));
    bag.slots[10] = Some(stack(STONE, 3));
    bag.slots[35] = Some(stack(STONE, 2));
    let take = request("exa:test_dismantle", 0, Some(35));
    let mut expected = bag.clone();
    expected.revision = 1;
    expected.slots[1] = Some(stack(BANDAGE, 1));
    expected.slots[10] = Some(stack(STONE, 1));
    expected.slots[35] = Some(stack(STONE, 1));
    assert_eq!(check(&table, &bag, take, &[]), Ok(expected));
    bag.slots[10] = None;
    assert_eq!(
        check(&table, &bag, take, &[]),
        Err(CraftError::MissingMaterial)
    );
}

#[test]
fn target_is_never_a_wear_tool_even_when_it_is_the_best_match() {
    let mut fix = repair(CROWBAR, 2);
    let mut take = dismantle(CROWBAR, vec![ordinary(STONE, 1)]);
    for row in [&mut fix, &mut take] {
        row.tools.push(tool(CROWBAR, 2));
    }
    let table = catalog(vec![fix, take]).unwrap();
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(stack(STONE, 2));
    bag.slots[1] = Some(crowbar([1; 16], 2));
    let fix = request("exa:test_repair", 0, Some(1));
    let take = request("exa:test_dismantle", 0, Some(1));
    for req in [fix, take] {
        assert_eq!(check(&table, &bag, req, &[]), Err(CraftError::MissingTool));
    }
    bag.slots[2] = Some(crowbar([2; 16], 3));
    let fixed = check(&table, &bag, fix, &[]).unwrap();
    assert_eq!(fixed.slots[1], Some(crowbar([1; 16], 4)));
    assert_eq!(fixed.slots[2], Some(crowbar([2; 16], 1)));
    let taken = check(&table, &bag, take, &[]).unwrap();
    assert_eq!(taken.slots[0], Some(stack(STONE, 3)));
    assert_eq!(taken.slots[1], None);
    assert_eq!(taken.slots[2], Some(crowbar([2; 16], 1)));
}

#[test]
fn hardest_wear_first_breaks_the_exact_match_and_ties_use_lowest_slot() {
    let mut row = craft(vec![new_tool(CROWBAR)]);
    row.tools = vec![tool(CROWBAR, 2), tool(CROWBAR, 5)];
    let mut bag = PlayerInventory::default();
    bag.slots.fill(Some(stack(STONE, 64)));
    bag.slots[1] = Some(crowbar([1; 16], 9));
    bag.slots[2] = Some(crowbar([2; 16], 1));
    bag.slots[3] = Some(crowbar([3; 16], 7));
    bag.slots[4] = Some(crowbar([4; 16], 7));
    bag.slots[35] = Some(crowbar([5; 16], 5));
    let make = request(&row.id, 0, None);
    let ids = [[6; 16]];
    let mut expected = bag.clone();
    expected.revision = 1;
    expected.slots[0] = Some(stack(STONE, 63));
    expected.slots[3] = Some(crowbar([3; 16], 5));
    expected.slots[35] = Some(crowbar(ids[0], crowbar_max()));
    for _ in 0..2 {
        let table = catalog(vec![row.clone()]).unwrap();
        assert_eq!(check(&table, &bag, make, &ids).unwrap(), expected);
        row.tools.reverse();
    }
    let table = catalog(vec![row.clone()]).unwrap();
    bag.slots[35] = Some(crowbar([5; 16], 6));
    assert_eq!(check(&table, &bag, make, &ids), Err(CraftError::NoSpace));
    for i in [3, 4, 35] {
        bag.slots[i] = None;
    }
    assert_eq!(
        check(&table, &bag, make, &ids),
        Err(CraftError::MissingTool)
    );
}

#[test]
fn new_tools_require_exact_fresh_ids_and_last_output_failure_is_atomic() {
    let items = registry().unwrap();
    let row = dismantle(
        CROWBAR,
        vec![new_tool(CROWBAR), ordinary(BANDAGE, 1), new_tool(CROWBAR)],
    );
    let table = catalog(vec![row]).unwrap();
    let take = request("exa:test_dismantle", 0, Some(1));
    let mut bag = PlayerInventory::default();
    let old = 1_u128.to_le_bytes();
    bag.slots[1] = Some(crowbar(old, 2));
    bag.slots[3..].fill(Some(stack(STONE, 64)));
    let [a, b] = [[2; 16], [3; 16]];
    let mut expected = bag.clone();
    expected.revision = 1;
    expected.slots[0] = Some(crowbar(a, crowbar_max()));
    expected.slots[1] = Some(stack(BANDAGE, 1));
    expected.slots[2] = Some(crowbar(b, crowbar_max()));
    assert_eq!(check(&table, &bag, take, &[a, b]), Ok(expected));
    for ids in [&[][..], &[a], &[a, b, [4; 16]], &[a, [0; 16]]] {
        assert_eq!(
            take.apply(items, &table, &bag, ids),
            Err(CraftError::InvalidInstance)
        );
    }
    for ids in [[a, a], [a, old]] {
        assert_eq!(
            take.apply(items, &table, &bag, &ids),
            Err(CraftError::DuplicateUuid)
        );
    }
    bag.slots[2] = Some(stack(STONE, 64));
    assert_eq!(check(&table, &bag, take, &[a, b]), Err(CraftError::NoSpace));
}

#[test]
fn preview_handles_a_full_bag_of_colliding_ids_and_all_new_tools() {
    let mut row = dismantle(CROWBAR, vec![new_tool(CROWBAR); INVENTORY_SLOTS]);
    row.tools = vec![tool(CROWBAR, 1); INVENTORY_SLOTS - 1];
    let table = catalog(vec![row]).unwrap();
    let take = request("exa:test_dismantle", 0, Some(0));
    let mut bag = PlayerInventory::default();
    for (i, slot) in bag.slots.iter_mut().enumerate() {
        *slot = Some(crowbar((i as u128 + 1).to_le_bytes(), 1));
    }
    let ids: Vec<_> = (1..=INVENTORY_SLOTS as u128)
        .map(u128::to_be_bytes)
        .collect();
    let made = check(&table, &bag, take, &ids).unwrap();
    for (slot, id) in made.slots.iter().zip(ids) {
        assert_eq!(*slot, Some(crowbar(id, crowbar_max())));
    }
}
