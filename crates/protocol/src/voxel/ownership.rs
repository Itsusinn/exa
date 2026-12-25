//! Shared ownership facts, also compiled directly by the Verus entry point.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(not(verus_keep_ghost))]
use serde::{Deserialize, Serialize};

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const CONTAINER_SLOTS: usize = 24;
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const CONTAINER_STACK_LIMIT: u32 = 999;

/// Container identity is its voxel coordinate, independent of scene/ECS IDs.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(verus_keep_ghost), derive(Clone, Serialize, Deserialize))]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub struct ContainerSnapshot {
    pub position: [i32; 3],
    pub revision: u64,
    pub items: Vec<crate::InventoryEntry>,
}

#[derive(Debug, PartialEq)]
#[cfg_attr(not(verus_keep_ghost), derive(Clone, Serialize, Deserialize))]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub struct GroundItem3d {
    pub id: u32,
    pub position: [f32; 3],
    #[cfg_attr(not(verus_keep_ghost), serde(alias = "name"))]
    pub item_id: String,
    #[cfg_attr(not(verus_keep_ghost), serde(default))]
    pub instance: Option<crate::ItemInstance>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub struct CharacterLife {
    pub generation: u32,
    pub died_at: Option<crate::WorldClock>,
}

#[cfg(not(verus_keep_ghost))]
impl Default for CharacterLife {
    fn default() -> Self {
        Self {
            generation: 1,
            died_at: None,
        }
    }
}
