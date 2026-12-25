#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const WORLD_HEIGHT: i32 = 128;
/// Conservative f32 physics/rendering precision limit.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const WORLD_LIMIT: i32 = 32_768;
