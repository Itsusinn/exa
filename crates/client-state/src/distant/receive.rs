#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use exa_protocol::{column_in_world, payload};

use exa_protocol::{valid_column, valid_distant_tile, DistantTileKey};

/* Advance only on a valid newer view, without planning rejected views.
 * Origin Rust: <none; new executable code>
 */

#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires epoch > *old(current) && column_in_world(center) ==> *old(clock) < u64::MAX && plan.requires((center,)),
    ensures
        r.is_some() == (epoch > *old(current) && column_in_world(center)),
        r matches Some(p) ==> {
            &&& plan.ensures((center,),p)
            &&& *final(current) == epoch
            &&& *final(position) == center
            &&& *final(clock) == *old(clock) + 1
        },
        r.is_none() ==> *final(current) == *old(current) && *final(position) == *old(position) && *final(clock) == *old(clock),
))]
pub(super) fn view<P>(
    current: &mut u64,
    position: &mut [i32; 2],
    clock: &mut u64,
    epoch: u64,
    center: [i32; 2],
    plan: impl FnOnce([i32; 2]) -> P,
) -> Option<P> {
    if epoch == 0 || epoch <= *current || !valid_column(center) {
        return None;
    }
    let next = plan(center);
    *current = epoch;
    *position = center;
    *clock += 1;
    Some(next)
}

/* Consume the entire message so an obsolete payload cannot be installed.
 * Origin Rust: <none; new executable code>
 */

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(super) struct Incoming {
    pub epoch: u64,
    pub key: DistantTileKey,
    pub revision: u64,
    pub blocks: Vec<u8>,
}

impl Incoming {
    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        requires *old(clock) < u64::MAX,
        ensures
            r.is_some() == (self.epoch != 0 && self.epoch == current && desired && payload(self.key,self.blocks@)
                && (previous matches Some(n) ==> self.revision > n)),
            r matches Some(pair) ==> {
                &&& pair.0 == self
                &&& pair.1 == *final(clock) == *old(clock) + 1
                &&& previous matches Some(n) ==> pair.0.revision > n
            },
            r.is_none() ==> *final(clock) == *old(clock),
    ))]
    pub(super) fn accept(
        self,
        current: u64,
        desired: bool,
        previous: Option<u64>,
        clock: &mut u64,
    ) -> Option<(Self, u64)> {
        if self.epoch == 0
            || self.epoch != current
            || !desired
            || !valid_distant_tile(self.key, &self.blocks)
        {
            return None;
        }
        if let Some(n) = previous {
            if self.revision <= n {
                return None;
            }
        }
        *clock += 1;
        Some((self, *clock))
    }
}
