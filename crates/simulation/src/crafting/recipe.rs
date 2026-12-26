use super::{apply, check_snapshot, Craft, CraftError, ToolAction, ToolChange};
use exa_model::{
    item::{ItemInstance, ItemRegistry},
    recipe::{ItemAmount, RecipeOperation, RecipeOutput, RecipeRegistry, ToolRequirement},
    InventoryEntry, PlayerInventory, INVENTORY_SLOTS,
};
use std::cmp::Reverse;

/// Bind only a recipe ID and an optional target to a specific inventory revision.
/// Use the same item registry that validated the recipes.
#[derive(Clone, Copy, Debug)]
pub struct RecipeRequest<'a> {
    pub recipe_id: &'a str,
    pub expected_revision: u64,
    /// Required for dismantling and repair, forbidden for crafting.
    pub target_slot: Option<u8>,
}

impl RecipeRequest<'_> {
    /// Pin the exact stack for later comparison. Run preflight first to also
    /// validate whether this recipe requires or forbids a target.
    pub fn bind_target(
        self,
        inventory: &PlayerInventory,
    ) -> Result<Option<(u8, InventoryEntry)>, CraftError> {
        check_snapshot(inventory, self.expected_revision)?;
        self.target_slot
            .map(|slot| Ok((slot, target_entry(inventory, slot)?.clone())))
            .transpose()
    }

    /// Check feasibility without allocating world identities or exposing a candidate bag.
    pub fn preview(
        self,
        items: &ItemRegistry,
        recipes: &RecipeRegistry,
        inventory: &PlayerInventory,
    ) -> Result<(), CraftError> {
        self.run(items, recipes, inventory, None).map(|_| ())
    }

    /// Supply one UUID per NewTool in output order. The authority must authorize
    /// the recipe, ensure world-wide uniqueness and commit against the same snapshot.
    pub fn apply(
        self,
        items: &ItemRegistry,
        recipes: &RecipeRegistry,
        inventory: &PlayerInventory,
        new_tool_uuids: &[[u8; 16]],
    ) -> Result<PlayerInventory, CraftError> {
        self.run(items, recipes, inventory, Some(new_tool_uuids))
    }

    fn run(
        self,
        items: &ItemRegistry,
        recipes: &RecipeRegistry,
        inventory: &PlayerInventory,
        new_tool_uuids: Option<&[[u8; 16]]>,
    ) -> Result<PlayerInventory, CraftError> {
        check_snapshot(inventory, self.expected_revision)?;
        let recipe = recipes
            .get(self.recipe_id)
            .ok_or(CraftError::UnknownRecipe)?;
        let target = |id: &str| {
            let slot = self.target_slot.ok_or(CraftError::InvalidTarget)?;
            let entry = target_entry(inventory, slot)?;
            if entry.item_id != id {
                return Err(CraftError::TargetChanged);
            }
            Ok((slot, entry))
        };
        let mut tools = Vec::with_capacity(recipe.tools.len() + 1);
        let mut consumed = None;
        let products: &[RecipeOutput] = match &recipe.operation {
            RecipeOperation::Craft { outputs } => {
                if self.target_slot.is_some() {
                    return Err(CraftError::InvalidTarget);
                }
                outputs
            }
            RecipeOperation::Dismantle {
                target: id,
                outputs,
            } => {
                let (slot, entry) = target(id)?;
                consumed = Some((
                    slot,
                    InventoryEntry {
                        quantity: 1,
                        ..entry.clone()
                    },
                ));
                outputs
            }
            RecipeOperation::Repair {
                target: id,
                restore,
            } => {
                let (slot, entry) = target(id)?;
                tools.push(ToolChange {
                    slot,
                    item_id: id,
                    original: entry.instance.ok_or(CraftError::InvalidInstance)?,
                    action: ToolAction::Repair(*restore),
                });
                &[]
            }
        };
        bind_tools(&recipe.tools, inventory, self.target_slot, &mut tools)?;
        let materials: Vec<_> = recipe.materials.iter().map(ordinary).collect();
        let outputs = bind_outputs(products, items, inventory, new_tool_uuids)?;
        apply(
            items,
            inventory,
            self.expected_revision,
            Craft {
                target: consumed.as_ref().map(|(slot, entry)| (*slot, entry)),
                materials: &materials,
                tools: &tools,
                outputs: &outputs,
            },
        )
    }
}

fn target_entry(inventory: &PlayerInventory, slot: u8) -> Result<&InventoryEntry, CraftError> {
    inventory
        .slots
        .get(usize::from(slot))
        .ok_or(CraftError::InvalidSlot)?
        .as_ref()
        .ok_or(CraftError::TargetChanged)
}

fn bind_tools<'a>(
    requirements: &'a [ToolRequirement],
    inventory: &PlayerInventory,
    target: Option<u8>,
    changes: &mut Vec<ToolChange<'a>>,
) -> Result<(), CraftError> {
    let mut used = [false; INVENTORY_SLOTS];
    if let Some(slot) = target {
        used[usize::from(slot)] = true;
    }
    // Satisfy the strictest requirement first. Prefer exact wear so broken
    // tools release their slots before the shared insertion pass.
    let mut ordered: Vec<_> = requirements.iter().collect();
    ordered.sort_unstable_by_key(|req| Reverse(req.wear));
    for req in ordered {
        let (slot, original) = inventory
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                let entry = entry.as_ref()?;
                let tool = entry.instance?;
                (!used[i] && entry.item_id == req.item_id && tool.durability >= req.wear)
                    .then_some((i, tool))
            })
            .min_by_key(|(i, tool)| (tool.durability, *i))
            .ok_or(CraftError::MissingTool)?;
        used[slot] = true;
        changes.push(ToolChange {
            slot: slot as u8,
            item_id: &req.item_id,
            original,
            action: ToolAction::Wear(req.wear),
        });
    }
    Ok(())
}

fn ordinary(amount: &ItemAmount) -> InventoryEntry {
    InventoryEntry {
        item_id: amount.item_id.clone(),
        quantity: amount.quantity,
        instance: None,
    }
}

fn bind_outputs(
    products: &[RecipeOutput],
    items: &ItemRegistry,
    inventory: &PlayerInventory,
    supplied: Option<&[[u8; 16]]>,
) -> Result<Vec<InventoryEntry>, CraftError> {
    // At most one bag of original IDs can be occupied and one bag of new
    // tools can be requested. Preview IDs stay private even on success.
    let mut placeholders = (1..=2 * INVENTORY_SLOTS as u128)
        .map(u128::to_le_bytes)
        .filter(|id| {
            !inventory
                .iter()
                .any(|e| e.instance.is_some_and(|t| t.uuid == *id))
        });
    let mut ids = supplied.map(|ids| ids.iter().copied());
    let mut outputs = Vec::with_capacity(products.len());
    for product in products {
        outputs.push(match product {
            RecipeOutput::Ordinary(amount) => ordinary(amount),
            RecipeOutput::NewTool { item_id } => {
                let uuid = match &mut ids {
                    Some(ids) => ids.next(),
                    None => placeholders.next(),
                }
                .ok_or(CraftError::InvalidInstance)?;
                let durability = items
                    .get(item_id)
                    .ok_or(CraftError::UnknownItem)?
                    .durability_max
                    .ok_or(CraftError::InvalidInstance)?;
                InventoryEntry {
                    item_id: item_id.clone(),
                    quantity: 1,
                    instance: Some(ItemInstance { uuid, durability }),
                }
            }
        });
    }
    if ids.is_some_and(|ids| ids.len() != 0) {
        return Err(CraftError::InvalidInstance);
    }
    Ok(outputs)
}
