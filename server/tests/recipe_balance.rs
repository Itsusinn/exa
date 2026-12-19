//! Cross-step survival crafting paths and material-balance regressions.
use exa_model::{
    item::{ItemInstance, BANDAGE, CROWBAR},
    recipe::{ItemAmount, RecipeDefinition, RecipeOperation, RecipeOutput, RecipeRegistry},
};
use exa_protocol::{InventoryEntry, PlayerInventory};
use exa_server::items::registry;
use exa_simulation::crafting::{CraftError, RecipeRequest};
use std::collections::BTreeMap;

const WOOD: &str = "exa:wood";
const PLANK: &str = "exa:plank";
const STONE: &str = "exa:stone";
const CHAIR: &str = "exa:furniture/chair";

fn amount(item_id: &str, quantity: u32) -> ItemAmount {
    ItemAmount {
        item_id: item_id.into(),
        quantity,
    }
}

fn ordinary(item_id: &str, quantity: u32) -> RecipeOutput {
    RecipeOutput::Ordinary(amount(item_id, quantity))
}

fn craft(
    id: &str,
    materials: &[(&str, u32)],
    tool: Option<(&str, u32)>,
    outputs: Vec<RecipeOutput>,
) -> RecipeDefinition {
    RecipeDefinition {
        id: id.into(),
        materials: materials.iter().map(|(id, n)| amount(id, *n)).collect(),
        tools: tool
            .map(|(item_id, wear)| {
                vec![exa_model::recipe::ToolRequirement {
                    item_id: item_id.into(),
                    wear,
                }]
            })
            .unwrap_or_default(),
        operation: RecipeOperation::Craft { outputs },
    }
}

fn dismantle(id: &str, target: &str, outputs: Vec<RecipeOutput>) -> RecipeDefinition {
    RecipeDefinition {
        id: id.into(),
        materials: vec![],
        tools: vec![],
        operation: RecipeOperation::Dismantle {
            target: target.into(),
            outputs,
        },
    }
}

fn recipes() -> RecipeRegistry {
    let rows = vec![
        craft(
            "exa:test_planks",
            &[(WOOD, 2)],
            None,
            vec![ordinary(PLANK, 4)],
        ),
        craft(
            "exa:test_crowbar",
            &[(STONE, 2), (PLANK, 3)],
            None,
            vec![RecipeOutput::NewTool {
                item_id: CROWBAR.into(),
            }],
        ),
        craft(
            "exa:test_chair",
            &[(PLANK, 2)],
            Some((CROWBAR, 1)),
            vec![ordinary(CHAIR, 1)],
        ),
        dismantle("exa:test_chair_dismantle", CHAIR, vec![ordinary(PLANK, 1)]),
        // Deliberately impossible from the initial bag: self-dependency and
        // a mutually dependent pair must not count as obtained tools.
        craft(
            "exa:test_self_lock",
            &[(PLANK, 1)],
            Some((CROWBAR, 1)),
            vec![RecipeOutput::NewTool {
                item_id: CROWBAR.into(),
            }],
        ),
        craft(
            "exa:test_missing_stone",
            &[(STONE, 1), ("exa:iron_ore", 1)],
            None,
            vec![ordinary(BANDAGE, 1)],
        ),
    ];
    RecipeRegistry::new(registry().unwrap(), rows).unwrap()
}

fn stack(item_id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: item_id.into(),
        quantity,
        instance: None,
    }
}

fn count(bag: &PlayerInventory, item_id: &str) -> u32 {
    bag.iter()
        .filter(|entry| entry.item_id == item_id)
        .map(|entry| entry.quantity)
        .sum()
}

fn inventory_counts(bag: &PlayerInventory) -> BTreeMap<String, u32> {
    let mut counts = BTreeMap::new();
    for entry in bag.iter() {
        *counts.entry(entry.item_id.clone()).or_default() += entry.quantity;
    }
    counts
}

fn net_increases(before: &PlayerInventory, after: &PlayerInventory) -> BTreeMap<String, u32> {
    let before = inventory_counts(before);
    let after = inventory_counts(after);
    after
        .into_iter()
        .filter_map(|(id, quantity)| {
            let increase = quantity.saturating_sub(before.get(&id).copied().unwrap_or(0));
            (increase > 0).then_some((id, increase))
        })
        .collect()
}

fn settle(
    table: &RecipeRegistry,
    bag: &PlayerInventory,
    recipe_id: &str,
    target_slot: Option<u8>,
    tool_ids: &mut u8,
) -> Result<PlayerInventory, CraftError> {
    let request = RecipeRequest {
        recipe_id,
        expected_revision: bag.revision,
        target_slot,
    };
    request.preview(registry().unwrap(), table, bag)?;
    let definition = table.get(recipe_id).expect("recipe was previewed");
    let outputs = match &definition.operation {
        RecipeOperation::Craft { outputs } | RecipeOperation::Dismantle { outputs, .. } => {
            outputs.as_slice()
        }
        RecipeOperation::Repair { .. } => &[],
    };
    let new_tool_ids = outputs
        .iter()
        .filter(|output| matches!(output, RecipeOutput::NewTool { .. }))
        .map(|_| {
            *tool_ids += 1;
            [*tool_ids; 16]
        })
        .collect::<Vec<_>>();
    request.apply(registry().unwrap(), table, bag, &new_tool_ids)
}

#[test]
fn gather_to_first_tool_is_a_real_path_and_deadlocks_report_the_missing_step() {
    let table = recipes();
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(stack(WOOD, 4));
    bag.slots[1] = Some(stack(STONE, 2));
    let mut deadlock_bag = bag.clone();
    deadlock_bag.slots[2] = Some(stack(PLANK, 2));
    let mut tool_ids = 10;

    let before = deadlock_bag.clone();
    assert_eq!(
        settle(
            &table,
            &deadlock_bag,
            "exa:test_self_lock",
            None,
            &mut tool_ids
        ),
        Err(CraftError::MissingTool),
        "self-dependent tool recipe has no existing tool instance"
    );
    assert_eq!(
        settle(&table, &bag, "exa:test_missing_stone", None, &mut tool_ids),
        Err(CraftError::MissingMaterial),
        "iron ore is the missing prerequisite"
    );
    assert_eq!(
        deadlock_bag, before,
        "failed previews/applications leave the bag intact"
    );

    let mutual_lock = RecipeRegistry::new(
        registry().unwrap(),
        vec![
            craft(
                "exa:test_mutual_tool",
                &[(CHAIR, 1)],
                None,
                vec![RecipeOutput::NewTool {
                    item_id: CROWBAR.into(),
                }],
            ),
            craft(
                "exa:test_mutual_chair",
                &[(PLANK, 1)],
                Some((CROWBAR, 1)),
                vec![ordinary(CHAIR, 1)],
            ),
        ],
    )
    .unwrap();
    assert_eq!(
        settle(
            &mutual_lock,
            &deadlock_bag,
            "exa:test_mutual_tool",
            None,
            &mut tool_ids
        ),
        Err(CraftError::MissingMaterial),
        "the crowbar recipe waits on a chair"
    );
    assert_eq!(
        settle(
            &mutual_lock,
            &deadlock_bag,
            "exa:test_mutual_chair",
            None,
            &mut tool_ids
        ),
        Err(CraftError::MissingTool),
        "the chair recipe waits on the missing crowbar"
    );

    let mut with_one_chair = deadlock_bag.clone();
    with_one_chair.slots[3] = Some(stack(CHAIR, 1));
    let mut positive_tool_ids = 80;
    let equipped = settle(
        &mutual_lock,
        &with_one_chair,
        "exa:test_mutual_tool",
        None,
        &mut positive_tool_ids,
    )
    .expect("providing only the missing chair breaks the dependency cycle");
    let finished = settle(
        &mutual_lock,
        &equipped,
        "exa:test_mutual_chair",
        None,
        &mut positive_tool_ids,
    )
    .expect("the newly made crowbar now permits the chair recipe");
    assert_eq!(count(&finished, CHAIR), 1);
    assert_eq!(count(&finished, CROWBAR), 1);

    let planks_once = settle(&table, &bag, "exa:test_planks", None, &mut tool_ids)
        .expect("wood must produce the intermediate planks");
    assert_eq!(count(&planks_once, PLANK), 4, "wood -> planks");
    let planks = settle(&table, &planks_once, "exa:test_planks", None, &mut tool_ids)
        .expect("remaining wood must support the second intermediate batch");
    assert_eq!(count(&planks, PLANK), 8);
    let equipped = settle(&table, &planks, "exa:test_crowbar", None, &mut tool_ids)
        .expect("two stones and three planks must produce the first tool");
    let tool = equipped
        .iter()
        .find(|entry| entry.item_id == CROWBAR)
        .expect("the crafted tool must exist in inventory");
    assert_eq!(tool.instance.unwrap().uuid, [11; 16]);
    assert_eq!(tool.instance.unwrap().durability, 60);
    assert_eq!(count(&equipped, STONE), 0);
    assert_eq!(count(&equipped, PLANK), 5);

    let used = settle(&table, &equipped, "exa:test_chair", None, &mut tool_ids)
        .expect("existing crowbar must unlock the next operation");
    assert_eq!(count(&used, CHAIR), 1);
    let used_tool = used.iter().find(|entry| entry.item_id == CROWBAR).unwrap();
    assert_eq!(used_tool.instance.unwrap().uuid, [11; 16]);
    assert_eq!(used_tool.instance.unwrap().durability, 59);
}

#[test]
fn repeated_craft_dismantle_cycles_do_not_gain_materials() {
    let table = recipes();
    let mut bag = PlayerInventory::default();
    bag.slots[0] = Some(stack(PLANK, 6));
    bag.slots[1] = Some(InventoryEntry {
        instance: Some(ItemInstance {
            uuid: [31; 16],
            durability: 5,
        }),
        ..stack(CROWBAR, 1)
    });
    let mut tool_ids = 40;
    for round in 0..3 {
        let round_start = bag.clone();
        let made = settle(&table, &bag, "exa:test_chair", None, &mut tool_ids)
            .unwrap_or_else(|error| panic!("craft round {} failed: {error:?}", round + 1));
        assert_eq!(
            count(&made, CHAIR),
            1,
            "round {} must make a chair",
            round + 1
        );
        let chair_slot = made
            .slots
            .iter()
            .position(|entry| entry.as_ref().is_some_and(|e| e.item_id == CHAIR))
            .expect("crafted chair target slot");
        bag = settle(
            &table,
            &made,
            "exa:test_chair_dismantle",
            Some(chair_slot as u8),
            &mut tool_ids,
        )
        .unwrap_or_else(|error| panic!("dismantle round {} failed: {error:?}", round + 1));
        assert!(
            net_increases(&round_start, &bag).is_empty(),
            "round {} must not increase any carried item ID",
            round + 1
        );
        assert_eq!(
            count(&bag, CHAIR),
            0,
            "round {} dismantles its chair",
            round + 1
        );
        assert_eq!(count(&bag, PLANK), 5 - round as u32);
        let tool = bag.iter().find(|entry| entry.item_id == CROWBAR).unwrap();
        assert_eq!(tool.instance.unwrap().uuid, [31; 16]);
        assert_eq!(tool.instance.unwrap().durability, 4 - round as u32);
    }

    assert_eq!(count(&bag, PLANK), 3);
    assert_eq!(count(&bag, CHAIR), 0);
    assert_eq!(count(&bag, CROWBAR), 1);
    assert_eq!(count(&bag, WOOD), 0);
    assert_eq!(count(&bag, STONE), 0);
    assert_eq!(
        count(&bag, BANDAGE),
        0,
        "unrelated products are accounted for too"
    );
}

#[test]
fn deliberately_overgenerous_dismantle_is_detected_by_the_balance_check() {
    for (outputs, expected_increase) in [
        (
            vec![ordinary(PLANK, 3)],
            BTreeMap::from([(PLANK.into(), 1)]),
        ),
        (
            vec![ordinary(PLANK, 2), ordinary(STONE, 1)],
            BTreeMap::from([(STONE.into(), 1)]),
        ),
    ] {
        let table = RecipeRegistry::new(
            registry().unwrap(),
            vec![
                craft(
                    "exa:test_bad_chair",
                    &[(PLANK, 2)],
                    None,
                    vec![ordinary(CHAIR, 1)],
                ),
                dismantle("exa:test_bad_chair_dismantle", CHAIR, outputs),
            ],
        )
        .unwrap();
        let mut bag = PlayerInventory::default();
        bag.slots[0] = Some(stack(PLANK, 1));
        bag.slots[7] = Some(stack(PLANK, 1));
        let mut tool_ids = 50;
        let made = settle(&table, &bag, "exa:test_bad_chair", None, &mut tool_ids).unwrap();
        let chair_slot = made
            .slots
            .iter()
            .position(|entry| entry.as_ref().is_some_and(|e| e.item_id == CHAIR))
            .unwrap();
        let dismantled = settle(
            &table,
            &made,
            "exa:test_bad_chair_dismantle",
            Some(chair_slot as u8),
            &mut tool_ids,
        )
        .unwrap();
        assert_eq!(net_increases(&bag, &dismantled), expected_increase);
    }
}
