//! Shared payload and capacity for prediction and authority.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

pub use exa_model::player::PlayerInput;

/// Server inbox capacity and maximum client inputs awaiting execution acknowledgement.
/// Includes inputs still in transport so a stalled server cannot overflow its inbox.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const MAX_PENDING_INPUTS: usize = 16;

#[cfg(verus_keep_ghost)]
verus! {
    pub type Queue = Seq<(u32, PlayerInput)>;

    pub open spec fn ordered(q: Queue, upper: int) -> bool {
        &&& q.len() <= MAX_PENDING_INPUTS
        &&& forall|i: int| 0 <= i < q.len() ==> 0 < #[trigger] q[i].0 <= upper
        &&& forall|i: int, j: int| 0 <= i < j < q.len() ==>
            #[trigger] q[i].0 < #[trigger] q[j].0
    }

    pub open spec fn after(q: Queue, ack: u32) -> bool {
        forall|i: int| 0 <= i < q.len() ==> #[trigger] q[i].0 > ack
    }
}
