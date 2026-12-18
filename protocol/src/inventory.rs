use crate::InventoryEntry;
use serde::{Deserialize, Serialize};

pub const HOTBAR_SLOTS: usize = 9;
pub const INVENTORY_SLOTS: usize = 36;
pub use exa_model::item::ITEM_STACK_LIMIT;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerInventory {
    /// Slots 0..9 are the hotbar; 9..36 are the main inventory.
    pub slots: Vec<Option<InventoryEntry>>,
    pub revision: u64,
    pub selected: u8,
}
impl Default for PlayerInventory {
    fn default() -> Self {
        Self {
            slots: vec![None; INVENTORY_SLOTS],
            revision: 0,
            selected: 0,
        }
    }
}
/// Whole-inventory totals. Unmeasured legacy items are reported separately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CarryLoad {
    pub mass_g: u64,
    pub volume_ml: u64,
    pub unmeasured: u64,
}

impl PlayerInventory {
    pub fn load(&self, registry: &crate::ItemRegistry) -> CarryLoad {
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum InventoryCommand {
    Select {
        slot: u8,
    },
    Move {
        revision: u64,
        from: u8,
        to: u8,
        quantity: u32,
    },
    QuickMove {
        revision: u64,
        slot: u8,
    },
}
