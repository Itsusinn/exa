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
    pub instance: Option<crate::ItemInstance>,
}

impl InventoryEntry {
    #[cfg_attr(verus_keep_ghost, verus_spec(
        returns self.instance.is_none() && other.instance.is_none() && self.item_id@ == other.item_id@,
    ))]
    pub fn stacks_with(&self, other: &Self) -> bool {
        self.instance.is_none() && other.instance.is_none() && self.item_id == other.item_id
    }
}

#[cfg(not(verus_keep_ghost))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogEntry {
    pub text: String,
    pub color: u32,
    pub turn: u64,
}
