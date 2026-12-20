use exa_model::{
    item::ItemInstance,
    recipe::{RecipeOperation, RecipeOutput, RecipeRegistry},
};
use exa_protocol::{InventoryEntry, PlayerInventory};
use exa_server::items::registry;
use exa_simulation::crafting::{CraftError, RecipeRequest};
use std::collections::BTreeMap;

pub fn settle(
    table: &RecipeRegistry,
    inventory: &PlayerInventory,
    recipe_id: &str,
    target_slot: Option<u8>,
    next_uuid: &mut u8,
) -> Result<PlayerInventory, CraftError> {
    let request = RecipeRequest {
        recipe_id,
        expected_revision: inventory.revision,
        target_slot,
    };
    request.preview(registry().unwrap(), table, inventory)?;
    let definition = table.get(recipe_id).expect("previewed recipe");
    let outputs: &[RecipeOutput] = match &definition.operation {
        RecipeOperation::Craft { outputs } | RecipeOperation::Dismantle { outputs, .. } => outputs,
        RecipeOperation::Repair { .. } => &[],
    };
    let ids = outputs
        .iter()
        .filter(|output| matches!(output, RecipeOutput::NewTool { .. }))
        .map(|_| {
            *next_uuid += 1;
            [*next_uuid; 16]
        })
        .collect::<Vec<_>>();
    request.apply(registry().unwrap(), table, inventory, &ids)
}

pub fn counts(inventory: &PlayerInventory) -> BTreeMap<String, u32> {
    let mut result = BTreeMap::new();
    for entry in inventory.iter() {
        *result.entry(entry.item_id.clone()).or_default() += entry.quantity;
    }
    result
}

pub fn net_increases(before: &PlayerInventory, after: &PlayerInventory) -> BTreeMap<String, u32> {
    let before = counts(before);
    counts(after)
        .into_iter()
        .filter_map(|(id, quantity)| {
            let added = quantity.saturating_sub(before.get(&id).copied().unwrap_or(0));
            (added > 0).then_some((id, added))
        })
        .collect()
}

pub fn insert_tool(
    inventory: &mut PlayerInventory,
    slot: usize,
    id: &str,
    uuid: [u8; 16],
    durability: u32,
) {
    inventory.slots[slot] = Some(InventoryEntry {
        item_id: id.into(),
        quantity: 1,
        instance: Some(ItemInstance { uuid, durability }),
    });
}
