//! Exact transfers between a player and one vehicle slot. Only the request
//! comes from controls. Recompute against live facts inside the world commit.
use crate::inventory::insert_target;
use exa_model::vehicle::{VehicleAssembly, CARGO_SLOTS};
use exa_protocol::{
    InventoryEntry, ItemRegistry, PlayerInventory, HOTBAR_SLOTS, INVENTORY_SLOTS, ITEM_STACK_LIMIT,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Deposit {
        from: u8,
    },
    /// None merges compatible stacks first, then uses free inventory slots.
    Withdraw {
        target: Option<u8>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CargoRequest {
    pub inventory_revision: u64,
    pub vehicle_revision: u64,
    pub direction: Direction,
    pub cargo_slot: u8,
    pub quantity: u32,
}

/// Borrow all nine physical slots, including holes. The assembly determines
/// whether the slots are accessible. Identity and world access are external.
#[derive(Clone, Copy, Debug)]
pub struct CargoView<'a> {
    pub revision: u64,
    pub assembly: VehicleAssembly,
    pub occupied: bool,
    pub moving: bool,
    pub slots: &'a [Option<InventoryEntry>],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CargoError {
    StaleInventory,
    StaleVehicle,
    InventoryRevisionExhausted,
    VehicleRevisionExhausted,
    InvalidVehicleRevision,
    InvalidInventory,
    InvalidCargo,
    DuplicateUuid,
    Occupied,
    Moving,
    MissingBox,
    BrokenBox,
    InvalidQuantity,
    InvalidCargoSlot,
    InvalidInventorySlot,
    EmptySource,
    InsufficientQuantity,
    IncompatibleTarget,
    CargoSlotFull,
    InventorySlotFull,
    InventoryFull,
}

/// The exact delta, with original instance data. For withdrawal the authority
/// passes only its quantity to Fleet and receives this item in the receipt.
#[derive(Debug, PartialEq)]
pub enum Transfer {
    Deposit(InventoryEntry),
    Withdraw(InventoryEntry),
}

#[derive(Debug, PartialEq)]
pub struct CargoCandidate {
    pub inventory: PlayerInventory,
    pub cargo_slot: usize,
    pub transfer: Transfer,
    /// Predicted postconditions for display and auditing.
    pub cargo_after: Option<InventoryEntry>,
    pub next_vehicle_revision: u64,
}

// Match saved-item and instance rules even for slots untouched by the action.
// Keep one UUID set across both owners, including the item about to move.
fn validate_slots(
    registry: &ItemRegistry,
    slots: &[Option<InventoryEntry>],
    seen: &mut BTreeSet<[u8; 16]>,
    invalid: CargoError,
) -> Result<(), CargoError> {
    for item in slots.iter().flatten() {
        if !ItemRegistry::valid_saved_id(&item.item_id)
            || !(1..=registry.stack_limit(&item.item_id)).contains(&item.quantity)
        {
            return Err(invalid);
        }
        let max = registry.get(&item.item_id).and_then(|d| d.durability_max);
        match (item.instance, max) {
            (None, None) => {}
            (Some(tool), Some(max))
                if item.quantity == 1
                    && tool.uuid != [0; 16]
                    && (1..=max).contains(&tool.durability) =>
            {
                if !seen.insert(tool.uuid) {
                    return Err(CargoError::DuplicateUuid);
                }
            }
            _ => return Err(invalid),
        }
    }
    Ok(())
}

fn take(slot: &mut Option<InventoryEntry>, quantity: u32) -> Result<InventoryEntry, CargoError> {
    let mut item = slot.take().ok_or(CargoError::EmptySource)?;
    let remainder = item
        .quantity
        .checked_sub(quantity)
        .ok_or(CargoError::InsufficientQuantity)?;
    if remainder != 0 {
        *slot = Some(InventoryEntry {
            quantity: remainder,
            ..item.clone()
        });
        item.quantity = quantity;
    }
    Ok(item)
}

fn put(
    registry: &ItemRegistry,
    slots: &mut [Option<InventoryEntry>],
    target: Option<u8>,
    item: &InventoryEntry,
    full: CargoError,
) -> Result<(), CargoError> {
    if let Some(index) = target {
        let slot = slots
            .get(usize::from(index))
            .ok_or(CargoError::InvalidInventorySlot)?;
        if slot.as_ref().is_some_and(|stack| !stack.stacks_with(item)) {
            return Err(CargoError::IncompatibleTarget);
        }
    }
    let moved = insert_target(registry.stack_limit(&item.item_id), slots, item, target)
        .map_err(|_| CargoError::InvalidInventorySlot)?;
    if moved != item.quantity {
        return Err(full);
    }
    Ok(())
}

/// A partial insertion only affects scratch slots and is discarded on error.
/// Prepare all other checks first. Pair a successful Fleet replacement at the
/// requested revision with infallible publication of the prepared inventory.
pub fn preview(
    registry: &ItemRegistry,
    inventory: &PlayerInventory,
    vehicle: CargoView<'_>,
    request: CargoRequest,
) -> Result<CargoCandidate, CargoError> {
    use CargoError::*;
    if request.inventory_revision != inventory.revision {
        return Err(StaleInventory);
    }
    if request.vehicle_revision != vehicle.revision {
        return Err(StaleVehicle);
    }
    if inventory.revision >= i64::MAX as u64 {
        return Err(InventoryRevisionExhausted);
    }
    if vehicle.revision == 0 {
        return Err(InvalidVehicleRevision);
    }
    if vehicle.revision >= i64::MAX as u64 {
        return Err(VehicleRevisionExhausted);
    }
    if vehicle.occupied {
        return Err(Occupied);
    }
    if vehicle.moving {
        return Err(Moving);
    }
    if vehicle.assembly.cargo_slots() == 0 {
        return Err(MissingBox);
    }
    if matches!(request.direction, Direction::Deposit { .. }) {
        vehicle.assembly.check_deposit().map_err(|_| BrokenBox)?;
    }
    if inventory.slots.len() != INVENTORY_SLOTS || usize::from(inventory.selected) >= HOTBAR_SLOTS {
        return Err(InvalidInventory);
    }
    if vehicle.slots.len() != CARGO_SLOTS {
        return Err(InvalidCargo);
    }
    if !(1..=ITEM_STACK_LIMIT).contains(&request.quantity) {
        return Err(InvalidQuantity);
    }
    let cargo_slot = usize::from(request.cargo_slot);
    let current = vehicle.slots.get(cargo_slot).ok_or(InvalidCargoSlot)?;
    let mut seen = BTreeSet::new();
    validate_slots(registry, &inventory.slots, &mut seen, InvalidInventory)?;
    validate_slots(registry, vehicle.slots, &mut seen, InvalidCargo)?;

    let mut inventory = inventory.clone();
    let mut cargo_after = current.clone();
    let transfer = match request.direction {
        Direction::Deposit { from } => {
            let slot = inventory
                .slots
                .get_mut(usize::from(from))
                .ok_or(InvalidInventorySlot)?;
            let item = take(slot, request.quantity)?;
            put(
                registry,
                std::slice::from_mut(&mut cargo_after),
                Some(0),
                &item,
                CargoSlotFull,
            )?;
            Transfer::Deposit(item)
        }
        Direction::Withdraw { target } => {
            let item = take(&mut cargo_after, request.quantity)?;
            let full = if target.is_some() {
                InventorySlotFull
            } else {
                InventoryFull
            };
            put(registry, &mut inventory.slots, target, &item, full)?;
            Transfer::Withdraw(item)
        }
    };
    inventory.revision += 1;
    Ok(CargoCandidate {
        inventory,
        cargo_slot,
        transfer,
        cargo_after,
        next_vehicle_revision: vehicle.revision + 1,
    })
}
