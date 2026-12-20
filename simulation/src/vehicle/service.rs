//! Pure preview and authoritative recomputation for one vehicle and one bag.
//! Only the request and expected revisions are intent. Derive the target and
//! inventory from live state. Check command identity, life, vehicle ID/revision,
//! reach, sight, cargo validity and placement clearance outside this module.
//! Commit both candidates and account for energy once, without an intervening tick.

use crate::crafting::{self, Craft, CraftError};
use exa_model::{
    item::ItemRegistry,
    vehicle::{ServiceContext, VehicleAssembly, VehicleError, VehiclePart, VehicleSlot},
};
use exa_protocol::{InventoryEntry, PlayerInventory, HOTBAR_SLOTS, INVENTORY_SLOTS};
use std::collections::BTreeSet;

/// Source is an absolute carried slot, including the hotbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceRequest {
    PlaceFrame {
        source: u8,
    },
    RecoverFrame,
    Install {
        mount: VehicleSlot,
        source: u8,
    },
    Remove {
        mount: VehicleSlot,
    },
    Repair {
        mount: VehicleSlot,
        source: u8,
    },
    LoadFuel {
        source: u8,
    },
    /// Preview with the displayed balance. Submit only after explicit confirmation
    /// of the same positive amount, vehicle identity and vehicle revision.
    DiscardFuel {
        expected_millijoules: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceTarget {
    /// A new placement site. Never substitute this for a missing vehicle.
    Placement,
    Existing {
        assembly: VehicleAssembly,
        context: ServiceContext,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VehicleChange {
    Create(VehicleAssembly),
    Recover,
    Replace(VehicleAssembly),
}

/// Each transfer is exactly one ordinary item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemChange {
    Consumed { source: u8, item_id: String },
    Returned(VehiclePart),
    Unchanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceEffect {
    None,
    Repaired { restored_points: u8 },
    Loaded { added_millijoules: u64 },
    Discarded { lost_millijoules: u64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServiceCandidate {
    pub vehicle: VehicleChange,
    pub inventory: PlayerInventory,
    pub item: ItemChange,
    pub effect: ServiceEffect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceError {
    WrongTarget,
    EmptySlot,
    EmptyFuel,
    FuelConfirmationMismatch { actual_millijoules: u64 },
    Vehicle(VehicleError),
    Inventory(CraftError),
}

impl From<VehicleError> for ServiceError {
    fn from(error: VehicleError) -> Self {
        Self::Vehicle(error)
    }
}

impl From<CraftError> for ServiceError {
    fn from(error: CraftError) -> Self {
        Self::Inventory(error)
    }
}

impl ServiceRequest {
    /// Call again with authoritative inputs even if a preview succeeded.
    pub fn apply(
        self,
        items: &ItemRegistry,
        inventory: &PlayerInventory,
        expected_inventory_revision: u64,
        target: ServiceTarget,
    ) -> Result<ServiceCandidate, ServiceError> {
        if inventory.revision != expected_inventory_revision {
            return Err(CraftError::RevisionMismatch.into());
        }
        if inventory.slots.len() != INVENTORY_SLOTS
            || usize::from(inventory.selected) >= HOTBAR_SLOTS
        {
            return Err(CraftError::InvalidInventory.into());
        }

        let source_id = |source: u8| {
            let slot = inventory
                .slots
                .get(usize::from(source))
                .ok_or(CraftError::InvalidSlot)?;
            let entry = slot.as_ref().ok_or(ServiceError::EmptySlot)?;
            Ok::<_, ServiceError>(entry.item_id.as_str())
        };
        let consumed = |source, id: &str| ItemChange::Consumed {
            source,
            item_id: id.into(),
        };
        let existing = || match target {
            ServiceTarget::Existing { assembly, context } => Ok((assembly, context)),
            ServiceTarget::Placement => Err(ServiceError::WrongTarget),
        };
        let (vehicle, item, effect) = match self {
            Self::PlaceFrame { source } => {
                if target != ServiceTarget::Placement {
                    return Err(ServiceError::WrongTarget);
                }
                let frame = VehiclePart::Frame.item_id();
                if source_id(source)? != frame {
                    return Err(VehicleError::WrongPart.into());
                }
                (
                    VehicleChange::Create(VehicleAssembly::default()),
                    consumed(source, frame),
                    ServiceEffect::None,
                )
            }
            Self::RecoverFrame => {
                let (assembly, context) = existing()?;
                assembly.check_recovery(context)?;
                (
                    VehicleChange::Recover,
                    ItemChange::Returned(VehiclePart::Frame),
                    ServiceEffect::None,
                )
            }
            Self::Install { mount, source } => {
                let (mut assembly, context) = existing()?;
                let part =
                    VehiclePart::from_item(source_id(source)?).ok_or(VehicleError::WrongPart)?;
                assembly.install(context, mount, part)?;
                (
                    VehicleChange::Replace(assembly),
                    consumed(source, part.item_id()),
                    ServiceEffect::None,
                )
            }
            Self::Remove { mount } => {
                let (mut assembly, context) = existing()?;
                let part = assembly.remove(context, mount)?;
                (
                    VehicleChange::Replace(assembly),
                    ItemChange::Returned(part),
                    ServiceEffect::None,
                )
            }
            Self::Repair { mount, source } => {
                let (mut assembly, context) = existing()?;
                let material = source_id(source)?;
                let restored_points = assembly.repair(context, mount, material)?;
                (
                    VehicleChange::Replace(assembly),
                    consumed(source, material),
                    ServiceEffect::Repaired { restored_points },
                )
            }
            Self::LoadFuel { source } => {
                let (mut assembly, context) = existing()?;
                let fuel = source_id(source)?;
                let added_millijoules = assembly.load_one(context, fuel)?;
                (
                    VehicleChange::Replace(assembly),
                    consumed(source, fuel),
                    ServiceEffect::Loaded { added_millijoules },
                )
            }
            Self::DiscardFuel {
                expected_millijoules,
            } => {
                let (mut assembly, context) = existing()?;
                let lost_millijoules = assembly.discard_fuel(context)?;
                if lost_millijoules == 0 {
                    return Err(ServiceError::EmptyFuel);
                }
                if lost_millijoules != expected_millijoules {
                    return Err(ServiceError::FuelConfirmationMismatch {
                        actual_millijoules: lost_millijoules,
                    });
                }
                (
                    VehicleChange::Replace(assembly),
                    ItemChange::Unchanged,
                    ServiceEffect::Discarded { lost_millijoules },
                )
            }
        };
        let inventory = item.settle(items, inventory, expected_inventory_revision)?;
        Ok(ServiceCandidate {
            vehicle,
            inventory,
            item,
            effect,
        })
    }
}

impl ItemChange {
    fn settle(
        &self,
        items: &ItemRegistry,
        inventory: &PlayerInventory,
        revision: u64,
    ) -> Result<PlayerInventory, CraftError> {
        let one = |id: &str| InventoryEntry {
            item_id: id.into(),
            quantity: 1,
            instance: None,
        };
        let entry;
        let craft = match self {
            Self::Consumed { source, item_id } => {
                entry = one(item_id);
                Craft {
                    target: Some((*source, &entry)),
                    ..Default::default()
                }
            }
            Self::Returned(part) => {
                entry = one(part.item_id());
                Craft {
                    outputs: std::slice::from_ref(&entry),
                    ..Default::default()
                }
            }
            Self::Unchanged => {
                validate_unchanged(items, inventory)?;
                return Ok(inventory.clone());
            }
        };
        crafting::apply(items, inventory, revision, craft)
    }
}

// Discard has no craft plan. Check the same saved stacks and tool identities
// read-only, including at the last representable revision (no increment).
fn validate_unchanged(items: &ItemRegistry, inventory: &PlayerInventory) -> Result<(), CraftError> {
    if inventory.revision > i64::MAX as u64 {
        return Err(CraftError::RevisionExhausted);
    }
    let mut seen = BTreeSet::new();
    for entry in inventory.iter() {
        let id = &entry.item_id;
        if !ItemRegistry::valid_saved_id(id)
            || !(1..=items.stack_limit(id)).contains(&entry.quantity)
        {
            return Err(CraftError::InvalidInventory);
        }
        match (
            entry.instance,
            items.get(id).and_then(|def| def.durability_max),
        ) {
            (None, None) => {}
            (Some(tool), Some(max)) if entry.quantity == 1 && tool.uuid != [0; 16] => {
                if !(1..=max).contains(&tool.durability) {
                    return Err(CraftError::InvalidDurability);
                }
                if !seen.insert(tool.uuid) {
                    return Err(CraftError::DuplicateUuid);
                }
            }
            _ => return Err(CraftError::InvalidInstance),
        }
    }
    Ok(())
}
