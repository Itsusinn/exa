//! Atomic candidates for one carried inventory and one utility device.
use crate::crafting::{self, Craft, CraftError};
use exa_model::{
    item::ItemRegistry,
    utility::{
        fuel_millijoules, GeneratorFuel, PurifierStock, PURIFIER_CAPACITY, PURIFIER_PRODUCT,
    },
    UtilityInventory,
};
use exa_protocol::{InventoryEntry, PlayerInventory, INVENTORY_SLOTS};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferRequest {
    /// One item from this exact zero-based hotbar or backpack slot.
    LoadFuel {
        slot: u8,
    },
    CollectWater {
        servings: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct TransferCandidate {
    pub inventory: PlayerInventory,
    pub change: TransferChange,
}

/// New device stock paired with the amount to record in the ledger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferChange {
    Loaded {
        fuel: GeneratorFuel,
        added_millijoules: u64,
    },
    Collected {
        stock: PurifierStock,
        taken_servings: u32,
    },
}

impl TransferChange {
    pub fn utility(self) -> UtilityInventory {
        match self {
            Self::Loaded { fuel, .. } => UtilityInventory::Fuel(fuel.remaining_millijoules()),
            Self::Collected { stock, .. } => UtilityInventory::DrinkingWater(stock.servings()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferError {
    InvalidUtilityInventory,
    EmptySlot,
    NotFuel,
    FuelCapacity,
    InvalidServings,
    InsufficientWater,
    Inventory(CraftError),
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidUtilityInventory => "设备库存无效或与操作不符。",
            Self::EmptySlot => "所选槽位为空。",
            Self::NotFuel => "所选物品不能作燃料。",
            Self::FuelCapacity => "燃料仓装不下整件燃料。",
            Self::InvalidServings => {
                return write!(f, "请领取 1 至 {PURIFIER_CAPACITY} 份饮用水。")
            }
            Self::InsufficientWater => "净水器中的饮用水不足。",
            Self::Inventory(CraftError::InvalidSlot) => "无效的随身槽位。",
            Self::Inventory(CraftError::NoSpace) => "背包装不下全部饮用水。",
            Self::Inventory(CraftError::RevisionMismatch) => "背包已变化，请重新选择。",
            Self::Inventory(CraftError::RevisionExhausted) => "背包版本已耗尽。",
            Self::Inventory(_) => "背包物品数据无效。",
        })
    }
}

impl TransferRequest {
    /// Preview or recompute from live facts, even while the machine is running.
    /// The authority checks device identity, kind, control revision and access,
    /// then commits both candidates and the ledger together without a step in between.
    pub fn apply(
        self,
        items: &ItemRegistry,
        inventory: &PlayerInventory,
        expected_inventory_revision: u64,
        utility: Option<UtilityInventory>,
    ) -> Result<TransferCandidate, TransferError> {
        use TransferError::*;
        // Report a replay before inspecting a slot or stock emptied by the first request.
        if inventory.revision != expected_inventory_revision {
            return Err(Inventory(CraftError::RevisionMismatch));
        }
        let entry;
        let (change, craft) = match (self, utility) {
            (Self::LoadFuel { slot }, Some(UtilityInventory::Fuel(mj))) => {
                let mut fuel =
                    GeneratorFuel::from_millijoules(mj).ok_or(InvalidUtilityInventory)?;
                let index = usize::from(slot);
                if index >= INVENTORY_SLOTS {
                    return Err(Inventory(CraftError::InvalidSlot));
                }
                let source = inventory
                    .slots
                    .get(index)
                    .ok_or(Inventory(CraftError::InvalidInventory))?
                    .as_ref()
                    .ok_or(EmptySlot)?;
                let added_millijoules = fuel.load_one(&source.item_id).ok_or_else(|| {
                    if fuel_millijoules(&source.item_id).is_some() {
                        FuelCapacity
                    } else {
                        NotFuel
                    }
                })?;
                entry = InventoryEntry {
                    item_id: source.item_id.clone(),
                    quantity: 1,
                    instance: None,
                };
                (
                    TransferChange::Loaded {
                        fuel,
                        added_millijoules,
                    },
                    Craft {
                        target: Some((slot, &entry)),
                        ..Default::default()
                    },
                )
            }
            (Self::CollectWater { servings }, Some(UtilityInventory::DrinkingWater(n))) => {
                let mut stock = PurifierStock::from_servings(n).ok_or(InvalidUtilityInventory)?;
                if !(1..=PURIFIER_CAPACITY).contains(&servings) {
                    return Err(InvalidServings);
                }
                if !stock.take(servings) {
                    return Err(InsufficientWater);
                }
                entry = InventoryEntry {
                    item_id: PURIFIER_PRODUCT.into(),
                    quantity: servings,
                    instance: None,
                };
                (
                    TransferChange::Collected {
                        stock,
                        taken_servings: servings,
                    },
                    Craft {
                        outputs: std::slice::from_ref(&entry),
                        ..Default::default()
                    },
                )
            }
            _ => return Err(InvalidUtilityInventory),
        };
        let inventory = crafting::apply(items, inventory, expected_inventory_revision, craft)
            .map_err(Inventory)?;
        Ok(TransferCandidate { inventory, change })
    }
}

#[cfg(test)]
mod tests;
