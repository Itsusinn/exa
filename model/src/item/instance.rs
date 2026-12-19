#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(not(verus_keep_ghost))]
use serde::{Deserialize, Serialize};

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const ITEM_STACK_LIMIT: u32 = 64;

/// A durable item's identity follows it across owners and inventory revisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub struct ItemInstance {
    pub uuid: [u8; 16],
    pub durability: u32,
}
