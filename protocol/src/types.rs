use serde::{Deserialize, Serialize};

/// Stable definition key. Display names are supplied once at login.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InventoryEntry {
    #[serde(alias = "name")]
    pub item_id: String,
    pub quantity: u32,
    #[serde(default)]
    pub instance: Option<crate::ItemInstance>,
}

impl InventoryEntry {
    pub fn stacks_with(&self, other: &Self) -> bool {
        self.instance.is_none() && other.instance.is_none() && self.item_id == other.item_id
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogEntry {
    pub text: String,
    pub color: u32,
    pub turn: u64,
}
