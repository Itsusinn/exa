//! Inventory changes shared by crafting and dismantling. A client can preview
//! a plan, but only the authority may derive it from game rules, allocate fresh
//! world-unique instances and commit the result against the same live inventory.
//! Never accept a client-supplied plan or replacement inventory as a grant.

use crate::inventory::insert;
use exa_model::{
    item::{ItemInstance, ItemRegistry, ITEM_STACK_LIMIT},
    InventoryEntry, PlayerInventory, HOTBAR_SLOTS, INVENTORY_SLOTS,
};
use std::collections::BTreeSet;

mod practice;
mod recipe;
pub use practice::{PracticeCandidate, PracticeError, PracticePreview};
pub use recipe::RecipeRequest;

// Even listing one unit per row cannot usefully exceed a whole inventory.
const MAX_ROWS: usize = INVENTORY_SLOTS * ITEM_STACK_LIMIT as usize;

#[derive(Clone, Copy, Debug, Default)]
pub struct Craft<'a> {
    /// Consume this quantity from this slot only, matching ID and full instance.
    /// Remaining ordinary units in the slot are available to materials.
    pub target: Option<(u8, &'a InventoryEntry)>,
    /// Ordinary items only. Repeated IDs consume additional units in slot order.
    pub materials: &'a [InventoryEntry],
    pub tools: &'a [ToolChange<'a>],
    /// In insertion order. Each new tool needs its own fresh instance.
    pub outputs: &'a [InventoryEntry],
}

#[derive(Clone, Copy, Debug)]
pub struct ToolChange<'a> {
    pub slot: u8,
    pub item_id: &'a str,
    pub original: ItemInstance,
    pub action: ToolAction,
}

/// Exact positive amounts. Wear to zero breaks the tool. Overdraw and
/// repairs beyond the definition's maximum are rejected, never clamped.
#[derive(Clone, Copy, Debug)]
pub enum ToolAction {
    Wear(u32),
    Repair(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CraftError {
    UnknownRecipe,
    InvalidTarget,
    MissingTool,
    RevisionMismatch,
    RevisionExhausted,
    InvalidInventory,
    InvalidPlan,
    InvalidQuantity,
    InvalidSlot,
    UnknownItem,
    InvalidInstance,
    DuplicateUuid,
    TargetChanged,
    MissingMaterial,
    ToolChanged,
    SlotConflict,
    InvalidDurability,
    NoSpace,
}

fn check_snapshot(inventory: &PlayerInventory, expected_revision: u64) -> Result<(), CraftError> {
    if inventory.revision != expected_revision {
        return Err(CraftError::RevisionMismatch);
    }
    if inventory.revision >= i64::MAX as u64 {
        return Err(CraftError::RevisionExhausted);
    }
    if inventory.slots.len() != INVENTORY_SLOTS || usize::from(inventory.selected) >= HOTBAR_SLOTS {
        return Err(CraftError::InvalidInventory);
    }
    Ok(())
}

/// Return one candidate revision or no changes. The target is consumed before
/// loose materials. Each tool can change once and cannot also be the target.
/// All deductions precede insertion, so outputs can reuse newly freed slots.
pub fn apply(
    registry: &ItemRegistry,
    inventory: &PlayerInventory,
    expected_revision: u64,
    craft: Craft<'_>,
) -> Result<PlayerInventory, CraftError> {
    check_snapshot(inventory, expected_revision)?;
    if craft.materials.len() > MAX_ROWS
        || craft.outputs.len() > MAX_ROWS
        || craft.tools.len() > INVENTORY_SLOTS
        || (craft.target.is_none()
            && craft.materials.is_empty()
            && craft.tools.is_empty()
            && craft.outputs.is_empty())
    {
        return Err(CraftError::InvalidPlan);
    }

    // Keep even consumed UUIDs reserved. Only an in-place repair can restore
    // an instance. Unknown saved keys may stay inert, never enter the plan.
    let mut seen = BTreeSet::new();
    for entry in inventory.iter() {
        if !ItemRegistry::valid_saved_id(&entry.item_id)
            || !(1..=registry.stack_limit(&entry.item_id)).contains(&entry.quantity)
        {
            return Err(CraftError::InvalidInventory);
        }
        let max = registry.get(&entry.item_id).and_then(|d| d.durability_max);
        check_instance(entry, max, &mut seen)?;
    }

    let mut next = inventory.clone();
    let mut bound = [false; INVENTORY_SLOTS];
    if let Some((index, target)) = craft.target {
        let def = registry
            .get(&target.item_id)
            .ok_or(CraftError::UnknownItem)?;
        if !(1..=def.stack_limit).contains(&target.quantity) {
            return Err(CraftError::InvalidQuantity);
        }
        let i = usize::from(index);
        let slot = next.slots.get_mut(i).ok_or(CraftError::InvalidSlot)?;
        let entry = slot.as_mut().ok_or(CraftError::TargetChanged)?;
        if entry.item_id != target.item_id
            || entry.instance != target.instance
            || entry.quantity < target.quantity
        {
            return Err(CraftError::TargetChanged);
        }
        entry.quantity -= target.quantity;
        if entry.quantity == 0 {
            *slot = None;
        }
        bound[i] = true;
    }
    for material in craft.materials {
        let def = registry
            .get(&material.item_id)
            .ok_or(CraftError::UnknownItem)?;
        if def.durability_max.is_some() || material.instance.is_some() {
            return Err(CraftError::InvalidInstance);
        }
        check_quantity(material.quantity, def.stack_limit)?;
        consume(&mut next, material)?;
    }
    for change in craft.tools {
        let i = usize::from(change.slot);
        let slot = next.slots.get_mut(i).ok_or(CraftError::InvalidSlot)?;
        if bound[i] {
            return Err(CraftError::SlotConflict);
        }
        bound[i] = true;
        change_tool(registry, slot, change)?;
    }
    for output in craft.outputs {
        let def = registry
            .get(&output.item_id)
            .ok_or(CraftError::UnknownItem)?;
        check_quantity(output.quantity, def.stack_limit)?;
        check_instance(output, def.durability_max, &mut seen)?;
        if insert(def.stack_limit, &mut next.slots, output) != output.quantity {
            return Err(CraftError::NoSpace);
        }
    }
    next.revision += 1;
    Ok(next)
}

fn check_quantity(quantity: u32, limit: u32) -> Result<(), CraftError> {
    // The validated registry caps each slot at ITEM_STACK_LIMIT (64).
    if !(1..=limit * INVENTORY_SLOTS as u32).contains(&quantity) {
        return Err(CraftError::InvalidQuantity);
    }
    Ok(())
}

fn check_instance(
    entry: &InventoryEntry,
    max: Option<u32>,
    seen: &mut BTreeSet<[u8; 16]>,
) -> Result<(), CraftError> {
    match (entry.instance, max) {
        (None, None) => Ok(()),
        (Some(tool), Some(max)) if entry.quantity == 1 && tool.uuid != [0; 16] => {
            if !(1..=max).contains(&tool.durability) {
                return Err(CraftError::InvalidDurability);
            }
            if !seen.insert(tool.uuid) {
                return Err(CraftError::DuplicateUuid);
            }
            Ok(())
        }
        _ => Err(CraftError::InvalidInstance),
    }
}

fn consume(inventory: &mut PlayerInventory, material: &InventoryEntry) -> Result<(), CraftError> {
    let mut left = material.quantity;
    for slot in &mut inventory.slots {
        let Some(entry) = slot.as_mut().filter(|e| e.stacks_with(material)) else {
            continue;
        };
        let taken = left.min(entry.quantity);
        left -= taken;
        entry.quantity -= taken;
        if entry.quantity == 0 {
            *slot = None;
        }
        if left == 0 {
            return Ok(());
        }
    }
    Err(CraftError::MissingMaterial)
}

fn change_tool(
    registry: &ItemRegistry,
    slot: &mut Option<InventoryEntry>,
    change: &ToolChange<'_>,
) -> Result<(), CraftError> {
    let max = registry
        .get(change.item_id)
        .ok_or(CraftError::UnknownItem)?
        .durability_max
        .ok_or(CraftError::InvalidInstance)?;
    let tool = slot
        .as_mut()
        .filter(|e| e.item_id == change.item_id)
        .and_then(|e| e.instance.as_mut())
        .filter(|tool| **tool == change.original)
        .ok_or(CraftError::ToolChanged)?;
    tool.durability = match change.action {
        ToolAction::Wear(0) | ToolAction::Repair(0) => return Err(CraftError::InvalidQuantity),
        ToolAction::Wear(n) => tool.durability.checked_sub(n),
        ToolAction::Repair(n) => tool.durability.checked_add(n).filter(|&d| d <= max),
    }
    .ok_or(CraftError::InvalidDurability)?;
    if tool.durability == 0 {
        *slot = None;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
