//! Pending inputs are a session FIFO. Only the server retires its prefix.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use exa_protocol::{after, ordered, Queue};

use exa_protocol::{PlayerInput, MAX_PENDING_INPUTS};
use std::collections::VecDeque;

type Pending = VecDeque<(u32, PlayerInput)>;

/* Establish both counter bounds at the start of each client session.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r.0@.len() == 0, r.1 == 1, r.2 == 0,
        ordered(r.0@, r.1 - 1), after(r.0@, r.2), r.2 < r.1,
))]
pub(super) fn new() -> (Pending, u32, u32) {
    (VecDeque::new(), 1, 0)
}

/* Keep the transport error intact across the verified send boundary.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(super) enum Reject {
    Waiting,
    Full,
    Unavailable,
    Transport(String),
}

/* Tie the mutation to the actual callback result, even for a nondeterministic transport.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires
        0 < *old(next) < u32::MAX,
        ordered(old(q)@, *old(next) - 1),
        old(q)@.len() < MAX_PENDING_INPUTS,
    ensures
        ordered(final(q)@, *final(next) - 1),
        (r is Ok) == (sent is Ok),
        r matches Ok(done) ==> sent == Ok(done),
        sent matches Err(e) ==> r == Err(Reject::Transport(e)),
        sent is Err ==> *final(next) == *old(next) && *final(q) == *old(q),
        sent is Ok ==> {
            &&& *final(next) == *old(next) + 1
            &&& final(q)@ == old(q)@.push((*old(next), input))
        },
))]
fn commit<T>(
    q: &mut Pending,
    next: &mut u32,
    input: PlayerInput,
    sent: Result<T, String>,
) -> Result<T, Reject> {
    let done = match sent {
        Err(error) => return Err(Reject::Transport(error)),
        Ok(done) => done,
    };
    q.push_back((*next, input));
    *next += 1;
    Ok(done)
}

/* Only the protocol wrapper constructs a ClientMessage and calls the real queue.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires
        *old(next) > 0, ordered(old(q)@, *old(next) - 1),
        playing && valid && *old(next) < u32::MAX && old(q)@.len() < MAX_PENDING_INPUTS
            ==> send.requires((*old(next), input)),
    ensures
        ordered(final(q)@, *final(next) - 1),
        (r == Err(Reject::Waiting)) == !playing,
        (r == Err(Reject::Full)) == (playing && old(q)@.len() >= MAX_PENDING_INPUTS),
        (r == Err(Reject::Unavailable)) == (playing && old(q)@.len() < MAX_PENDING_INPUTS
            && (!valid || *old(next) == u32::MAX)),
        r is Err ==> *final(next) == *old(next) && *final(q) == *old(q),
        r matches Err(Reject::Transport(e)) ==> send.ensures((*old(next), input), Err(e)),
        r matches Ok(done) ==> send.ensures((*old(next), input), Ok(done)),
        r is Ok ==> *final(next) == *old(next) + 1,
        r is Ok ==> final(q)@ == old(q)@.push((*old(next), input)),
        forall|ack: u32| ack < *old(next) && after(old(q)@, ack) ==>
            ack < *final(next) && after(final(q)@, ack),
))]
pub(super) fn submit<T>(
    q: &mut Pending,
    next: &mut u32,
    playing: bool,
    valid: bool,
    input: PlayerInput,
    send: impl FnOnce(u32, PlayerInput) -> Result<T, String>,
) -> Result<T, Reject> {
    if !playing {
        return Err(Reject::Waiting);
    }
    if q.len() >= MAX_PENDING_INPUTS {
        return Err(Reject::Full);
    }
    if !valid || *next == u32::MAX {
        return Err(Reject::Unavailable);
    }
    let sent = send(*next, input);
    commit(q, next, input, sent)
}

#[cfg(verus_keep_ghost)]
verus! {
    // The cut is unique: every discarded element was acknowledged, no survivor was.
    pub(crate) open spec fn suffix(before: Queue, remaining: Queue, ack: u32) -> bool {
        let cut = before.len() - remaining.len();
        &&& 0 <= cut
        &&& remaining == before[cut..]
        &&& forall|i: int| 0 <= i < cut ==> #[trigger] before[i].0 <= ack
        &&& after(remaining, ack)
    }
}

/* Reject stale snapshots before changing life or world state. Equal acks still carry updates.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires ordered(old(q)@, u32::MAX as int),
    ensures
        r == (seq >= *old(ack)),
        *final(ack) >= *old(ack),
        forall|sent: int| *old(ack) <= sent && seq <= sent && after(old(q)@, *old(ack))
            && #[trigger] ordered(old(q)@, sent) ==> *final(ack) <= sent
            && after(final(q)@, *final(ack)) && ordered(final(q)@, sent),
        !r ==> *final(q) == *old(q) && *final(ack) == *old(ack),
        r ==> *final(ack) == seq && after(final(q)@, seq),
        r && changed ==> final(q)@.len() == 0,
        r && !changed ==> suffix(old(q)@, final(q)@, seq),
        forall|upper: int| ordered(old(q)@, upper) ==> ordered(final(q)@, upper),
))]
pub(super) fn acknowledge(q: &mut Pending, ack: &mut u32, seq: u32, changed: bool) -> bool {
    if seq < *ack {
        return false;
    }
    *ack = seq;
    if changed {
        q.clear();
        return true;
    }
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            *ack == seq, seq >= *old(ack), !changed,
            ordered(old(q)@, u32::MAX as int),
            q@.len() <= old(q)@.len(),
            q@ == old(q)@[(old(q)@.len() - q@.len())..],
            forall|i: int| 0 <= i < old(q)@.len() - q@.len() ==> #[trigger] old(q)@[i].0 <= seq,
        decreases q@.len(),
    ))]
    #[allow(clippy::len_zero)] // Pinned vstd lacks VecDeque::front and is_empty contracts.
    while q.len() > 0 && q[0].0 <= seq {
        q.pop_front();
    }
    true
}

#[cfg(verus_keep_ghost)]
verus! {
    // Index zero is authority. Every later body is the result for one more input.
    pub(crate) open spec fn trace<B, K: Fn(B) -> bool, F: Fn(B, PlayerInput) -> B>(
        q: Queue, n: nat, start: B, end: B, known: K, step: F, bodies: Seq<B>,
    ) -> bool {
        &&& bodies.len() == n + 1
        &&& bodies[0] == start
        &&& bodies[n as int] == end
        &&& forall|j: int| 0 <= j < n ==> {
            let prev = #[trigger] bodies[j];
            let next = bodies[j + 1];
            known.ensures((prev,), false) && next == prev
                || known.ensures((prev,), true) && step.ensures((prev, q[j].1), next)
        }
    }
}

/* Traverse the exact FIFO from the authoritative body, testing terrain after every move.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires
        forall|b: B| known.requires((b,)),
        forall|b: B, p: PlayerInput| step.requires((b, p)),
    ensures exists|t: Seq<B>| #[trigger] trace(q@, q@.len(), start, r, known, step, t),
))]
pub(super) fn replay<B: Copy, K: Fn(B) -> bool, F: Fn(B, PlayerInput) -> B>(
    q: &Pending,
    start: B,
    known: K,
    step: F,
) -> B {
    #[cfg(verus_keep_ghost)]
    proof_decl! { let ghost mut bodies = seq![start]; }
    let mut body = start;
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= q@.len(),
            forall|b: B| known.requires((b,)),
            forall|b: B, p: PlayerInput| step.requires((b, p)),
            trace(q@, i as nat, start, body, known, step, bodies),
        decreases q@.len() - i,
    ))]
    while i < q.len() {
        if known(body) {
            body = step(body, q[i].1);
        }
        #[cfg(verus_keep_ghost)]
        proof! {
            bodies = bodies.push(body);
            assert(trace(q@, (i + 1) as nat, start, body, known, step, bodies));
        }
        i += 1;
    }
    body
}
