//! Per-connection sequence numbers survive character changes.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use exa_protocol::{after, ordered};

use exa_protocol::{PlayerInput, MAX_PENDING_INPUTS};
use std::collections::VecDeque;

/* Group both counters with the FIFO to state the snapshot and death invariants.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(super) struct Inputs {
    pub(super) last_seq: u32,
    pub(super) received: u32,
    pub(super) inbox: VecDeque<(u32, PlayerInput)>,
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(super) enum Reject {
    Invalid,
    Exhausted,
    OutOfOrder,
    Full,
}

#[cfg(verus_keep_ghost)]
verus! {
    impl Inputs {
        pub(crate) open spec fn valid(&self) -> bool {
            &&& self.last_seq <= self.received
            &&& ordered(self.inbox@, self.received as int)
            &&& after(self.inbox@, self.last_seq)
        }
    }
}

/* Initialize the two independent watermarks together.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r.valid(), r.last_seq == 0, r.received == 0, r.inbox@.len() == 0,
))]
pub(super) fn new() -> Inputs {
    Inputs {
        last_seq: 0,
        received: 0,
        inbox: VecDeque::new(),
    }
}

impl Inputs {
    /* Return a typed rejection so error formatting stays in the world adapter.
     * Origin Rust: <none; new executable code>
     */
    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        requires old(self).valid(),
        ensures
            final(self).valid(),
            final(self).last_seq == old(self).last_seq,
            (r is Ok) == (valid && seq == old(self).received + 1
                && old(self).inbox@.len() < MAX_PENDING_INPUTS),
            (r == Err(Reject::Invalid)) == !valid,
            (r == Err(Reject::Exhausted)) == (valid && old(self).received == u32::MAX),
            (r == Err(Reject::OutOfOrder)) == (valid && old(self).received < u32::MAX
                && seq != old(self).received + 1),
            (r == Err(Reject::Full)) == (valid && seq == old(self).received + 1
                && old(self).inbox@.len() >= MAX_PENDING_INPUTS),
            r is Err ==> *final(self) == *old(self),
            r is Ok ==> {
                &&& final(self).received == seq
                &&& final(self).inbox@ == if waiting { old(self).inbox@ }
                    else { old(self).inbox@.push((seq, input)) }
            },
    ))]
    pub(super) fn receive(
        &mut self,
        seq: u32,
        input: PlayerInput,
        valid: bool,
        waiting: bool,
    ) -> Result<(), Reject> {
        if !valid {
            return Err(Reject::Invalid);
        }
        if self.received == u32::MAX {
            return Err(Reject::Exhausted);
        }
        if seq != self.received + 1 {
            return Err(Reject::OutOfOrder);
        }
        if self.inbox.len() >= MAX_PENDING_INPUTS {
            return Err(Reject::Full);
        }
        self.received = seq;
        if !waiting {
            self.inbox.push_back((seq, input));
        }
        Ok(())
    }

    /* Only a completed step may publish a new acknowledgement.
     * Origin Rust: <none; new executable code>
     */
    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        requires old(self).valid(), forall|p: PlayerInput| step.requires((p,)),
        ensures
            final(self).valid(),
            final(self).received == old(self).received,
            step.ensures((r,), ()),
            old(self).inbox@.len() == 0 ==> {
                &&& r == idle
                &&& final(self).last_seq == old(self).last_seq
                &&& final(self).inbox@ == old(self).inbox@
            },
            old(self).inbox@.len() > 0 ==> {
                &&& (final(self).last_seq, r) == old(self).inbox@[0]
                &&& final(self).last_seq > old(self).last_seq
                &&& final(self).inbox@ == old(self).inbox@[1..]
            },
    ))]
    pub(super) fn execute(
        &mut self,
        idle: PlayerInput,
        step: impl FnOnce(PlayerInput),
    ) -> PlayerInput {
        if let Some((seq, input)) = self.inbox.pop_front() {
            step(input);
            self.last_seq = seq;
            input
        } else {
            step(idle);
            idle
        }
    }

    /* A skipped life may leave a gap between the last execution and the next input.
     * Origin Rust: <none; new executable code>
     */
    #[cfg_attr(verus_keep_ghost, verus_spec(
        requires old(self).valid(),
        ensures final(self).valid(), final(self).inbox@.len() == 0,
            final(self).last_seq == old(self).last_seq,
            final(self).received == old(self).received,
    ))]
    pub(super) fn end_life(&mut self) {
        self.inbox.clear();
    }

    /* Keep the snapshot projection independent of reception.
     * Origin Rust: <none; new executable code>
     */
    #[cfg_attr(verus_keep_ghost, verus_spec(returns self.last_seq))]
    pub(super) fn snapshot_seq(&self) -> u32 {
        self.last_seq
    }
}
