pub use exa_model::{
    inventory::{CarryLoad, PlayerInventory, HOTBAR_SLOTS, INVENTORY_SLOTS},
    item::ITEM_STACK_LIMIT,
};
use serde::{Deserialize, Serialize};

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
