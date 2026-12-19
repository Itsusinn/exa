#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(not(verus_keep_ghost))]
use serde::{Deserialize, Serialize};

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const ITEM_STACK_LIMIT: u32 = 64;

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[allow(clippy::redundant_static_lifetimes)] // verus_verify expands this type in a return position.
pub const CROWBAR: &'static str = "exa:crowbar";

/// A durable item's identity follows it across owners and inventory revisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub struct ItemInstance {
    pub uuid: [u8; 16],
    pub durability: u32,
}
