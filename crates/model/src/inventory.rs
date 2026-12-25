//! Carried slots and item identity shared by all inventory operations.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(not(verus_keep_ghost))]
use serde::{Deserialize, Serialize};

/// Stable definition key. Display names are supplied once at login.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(verus_keep_ghost), derive(Clone, Serialize, Deserialize))]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub struct InventoryEntry {
    #[cfg_attr(not(verus_keep_ghost), serde(alias = "name"))]
    pub item_id: String,
    pub quantity: u32,
    #[cfg_attr(not(verus_keep_ghost), serde(default))]
    pub instance: Option<crate::item::ItemInstance>,
}

impl InventoryEntry {
    #[cfg_attr(verus_keep_ghost, verus_spec(
        returns self.instance.is_none() && other.instance.is_none() && self.item_id@ == other.item_id@,
    ))]
    pub fn stacks_with(&self, other: &Self) -> bool {
        self.instance.is_none() && other.instance.is_none() && self.item_id == other.item_id
    }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const HOTBAR_SLOTS: usize = 9;
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const INVENTORY_SLOTS: usize = 36;

#[derive(Debug, PartialEq)]
#[cfg_attr(not(verus_keep_ghost), derive(Clone, Serialize, Deserialize))]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub struct PlayerInventory {
    /// Slots 0..9 are the hotbar; 9..36 are the main inventory.
    pub slots: Vec<Option<InventoryEntry>>,
    pub revision: u64,
    pub selected: u8,
}
#[cfg(not(verus_keep_ghost))]
impl Default for PlayerInventory {
    fn default() -> Self {
        Self {
            slots: vec![None; INVENTORY_SLOTS],
            revision: 0,
            selected: 0,
        }
    }
}
#[cfg(not(verus_keep_ghost))]
/// Whole-inventory totals. Unmeasured legacy items are reported separately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CarryLoad {
    pub mass_g: u64,
    pub volume_ml: u64,
    pub unmeasured: u64,
}

#[cfg(not(verus_keep_ghost))]
impl PlayerInventory {
    pub fn load(&self, registry: &crate::item::ItemRegistry) -> CarryLoad {
        let mut load = CarryLoad::default();
        for item in self.iter() {
            let n = u64::from(item.quantity);
            let def = registry.get(&item.item_id);
            let mass = def.and_then(|d| d.mass_g);
            let volume = def.and_then(|d| d.volume_ml);
            load.mass_g += n * u64::from(mass.unwrap_or_default());
            load.volume_ml += n * u64::from(volume.unwrap_or_default());
            if mass.is_none() || volume.is_none() {
                load.unmeasured += n;
            }
        }
        load
    }

    pub fn iter(&self) -> impl Iterator<Item = &InventoryEntry> {
        self.slots.iter().flatten()
    }
    pub fn len(&self) -> usize {
        self.iter().count()
    }
    pub fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }
}
