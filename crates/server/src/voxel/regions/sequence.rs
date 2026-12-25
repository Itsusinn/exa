#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/* Compare against the last committed sequence under the writer lock.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r == (previous matches Some(n) ==> n < candidate),
))]
pub(super) fn newer(previous: Option<u64>, candidate: u64) -> bool {
    match previous {
        Some(n) => n < candidate,
        None => true,
    }
}
