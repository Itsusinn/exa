//! The native regression and the Vest proof exercise the same two calls.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use super::{acceptance, accepts, canonical};

use crate::section::{pack, unpack, Invalid};

/* Test both directions with the original n, including unused palette entries.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r.is_ok() == accepts(data@, n),
        r matches Ok(words) ==> words@ == data@,
))]
pub(super) fn repack(data: &[u64], n: usize) -> Result<Vec<u64>, Invalid> {
    #[cfg(verus_keep_ghost)]
    proof! { acceptance(data@, n); }
    let xs = unpack(data, n)?;
    let words = pack(&xs, n);
    #[cfg(verus_keep_ghost)]
    proof! { canonical(data@, xs@, words@, n); }
    Ok(words)
}
