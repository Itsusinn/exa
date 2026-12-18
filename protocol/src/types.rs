use serde::{Deserialize, Serialize};

/// Stable definition key. Display names are supplied once at login.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InventoryEntry {
    #[serde(alias = "name")]
    pub item_id: String,
    pub quantity: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogEntry {
    pub text: String,
    pub color: u32,
    pub turn: u64,
}
