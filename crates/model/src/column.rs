#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use crate::WORLD_LIMIT;

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const CHUNK_EDGE: i32 = 16;

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn column_in_world(c: [i32; 2]) -> bool {
        &&& -32768 <= 16 * c[0] < 32768
        &&& -32768 <= 16 * c[1] < 32768
    }
}

/* Expand the two iterator steps for Verus.
 * Origin Rust: pub fn valid_column(c: [i32; 2]) -> bool {
 *     c.iter()
 *         .all(|v| (-WORLD_LIMIT / CHUNK_EDGE..WORLD_LIMIT / CHUNK_EDGE).contains(v))
 * }
 */

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == column_in_world(c)))]
pub fn valid_column(c: [i32; 2]) -> bool {
    let n = WORLD_LIMIT / CHUNK_EDGE;
    -n <= c[0] && c[0] < n && -n <= c[1] && c[1] < n
}
