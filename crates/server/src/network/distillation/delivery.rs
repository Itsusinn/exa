#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use exa_protocol::{DistillationReply, DistillationResult, DistillationStatus};

/* The cancellation handle is owned here, with the atomic store supplied by the caller.
 * Origin Rust: // Cancelling revokes publication immediately. The worker still owns the
 * // only compute slot until poll observes that its handle has finished.
 * enum Delivery {
 *     Running {
 *         player: u32,
 *         request: u64,
 *         cancelled: Arc<AtomicBool>,
 *     },
 *     Cancelling,
 * }
 */

#[cfg_attr(verus_keep_ghost, verus_verify)]
// Cancelling revokes publication immediately. The worker still owns the
// only compute slot until poll observes that its handle has finished.
pub(super) enum Delivery<C> {
    Running {
        player: u32,
        request: u64,
        cancelled: C,
    },
    Cancelling,
}

type Target = Option<(u32, Option<u64>)>;
type Outcome = Result<DistillationResult, String>;

#[cfg(verus_keep_ghost)]
verus! {
    pub(super) open spec fn revoke<C>(d: Delivery<C>, target: Target) -> bool {
        match d {
            Delivery::Running {player,request,..} =>
                target.is_none() || target == Some((player,None)) || target == Some((player,Some(request))),
            Delivery::Cancelling => false,
        }
    }
    pub(super) open spec fn deliver<C>(d: Delivery<C>, latest: Option<(u32,&DistillationReply)>, result: Outcome) -> Option<(u32,u64,Outcome)> {
        match (d,latest) {
            (Delivery::Running {player,request,..}, Some((owner,last))) =>
                if player == owner && last.request_id == request && last.status is Running {
                    Some((player,request,result))
                } else { None },
            _ => None,
        }
    }
}

/* Revocation changes publication rights without releasing the worker's slot.
 * Origin Rust: <none; new executable code>
 */

impl<C> Delivery<C> {
    #[cfg_attr(verus_keep_ghost, verus_spec(
        requires forall|token:&C| signal.requires((token,)),
        ensures
            !revoke(*old(self),target) ==> *final(self) == *old(self),
            revoke(*old(self),target) ==> {
                &&& *final(self) is Cancelling
                &&& *old(self) matches Self::Running{cancelled,..} ==> signal.ensures((&cancelled,),())
            },
    ))]
    pub(super) fn cancel(&mut self, target: Target, signal: impl FnOnce(&C)) {
        if let Self::Running {
            player,
            request,
            cancelled,
        } = &*self
        {
            if let Some((owner, id)) = target {
                if *player != owner {
                    return;
                }
                if let Some(wanted) = id {
                    if *request != wanted {
                        return;
                    }
                }
            }
            signal(cancelled);
            *self = Self::Cancelling;
        }
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        ensures r == deliver(self,latest,result),
    ))]
    pub(super) fn finish(
        self,
        latest: Option<(u32, &DistillationReply)>,
        result: Outcome,
    ) -> Option<(u32, u64, Outcome)> {
        let Self::Running {
            player, request, ..
        } = self
        else {
            return None;
        };
        let (owner, last) = latest?;
        if player != owner
            || last.request_id != request
            || !matches!(last.status, DistillationStatus::Running)
        {
            return None;
        }
        Some((player, request, result))
    }
}
