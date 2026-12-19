#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/* Parameterize the writer so the verified state owns the actual JoinSet.
 * Origin Rust: #[derive(Default)]
 * pub(super) enum Checkpoints {
 *     #[default]
 *     Idle,
 *     Requested,
 *     Writing(JoinSet<Result<()>>),
 *     WritingWithQueuedRequest(JoinSet<Result<()>>),
 * }
 *
 * impl Checkpoints {
 *     pub(super) fn request(&mut self) {
 *         *self = match std::mem::take(self) {
 *             Self::Idle | Self::Requested => Self::Requested,
 *             Self::Writing(writer) | Self::WritingWithQueuedRequest(writer) => {
 *                 Self::WritingWithQueuedRequest(writer)
 *             }
 *         };
 *     }
 *
 *     pub(super) fn ready(&self) -> bool {
 *         matches!(self, Self::Requested)
 *     }
 */

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(not(verus_keep_ghost), derive(Default))]
pub(crate) enum State<W> {
    #[cfg_attr(not(verus_keep_ghost), default)]
    Idle,
    Requested,
    Writing(W),
    WritingWithQueuedRequest(W),
}

#[cfg(verus_keep_ghost)]
verus! {
    impl<W> State<W> {
        pub(crate) open spec fn active(self) -> Option<W> {
            match self {
                Self::Writing(w) | Self::WritingWithQueuedRequest(w) => Some(w),
                _ => None,
            }
        }
        pub(crate) open spec fn pending(self) -> bool {
            self is Requested || self is WritingWithQueuedRequest
        }
    }
}

impl<W> State<W> {
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ensures final(self).active() == old(self).active(), final(self).pending(),
    ))]
    pub(crate) fn request(&mut self) {
        let mut old_state = Self::Idle;
        std::mem::swap(self, &mut old_state);
        *self = match old_state {
            Self::Idle | Self::Requested => Self::Requested,
            Self::Writing(writer) | Self::WritingWithQueuedRequest(writer) => {
                Self::WritingWithQueuedRequest(writer)
            }
        };
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        ensures r == (self.pending() && self.active().is_none()),
    ))]
    pub(crate) fn ready(&self) -> bool {
        matches!(self, Self::Requested)
    }

    /* Only a pending request without a writer may invoke the one-shot capture callback.
     * Origin Rust: <none; new executable code>
     */

    #[cfg_attr(verus_keep_ghost, verus_spec(
        requires *old(self) is Requested ==> launch.requires(()),
        ensures
            !(*old(self) is Requested) ==> *final(self) == *old(self),
            *old(self) is Requested ==> !final(self).pending() && launch.ensures((), final(self).active()),
    ))]
    pub(crate) fn start_with(&mut self, launch: impl FnOnce() -> Option<W>) {
        if !self.ready() {
            return;
        }
        *self = Self::Idle;
        if let Some(writer) = launch() {
            *self = Self::Writing(writer);
        }
    }

    /* Expose the same exclusive borrow to both completion paths.
     * Origin Rust: fn writer(&mut self) -> Option<&mut JoinSet<Result<()>>> {
     *         match self {
     *             Self::Writing(writer) | Self::WritingWithQueuedRequest(writer) => Some(writer),
     *             _ => None,
     *         }
     *     }
     */

    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        ensures
            r.is_some() == old(self).active().is_some(),
            final(self).pending() == old(self).pending(),
            r matches Some(w) ==> old(self).active() == Some(*w) && final(self).active() == Some(*final(w)),
            r.is_none() ==> *final(self) == *old(self),
    ))]
    pub(super) fn writer(&mut self) -> Option<&mut W> {
        match self {
            Self::Writing(writer) => Some(writer),
            Self::WritingWithQueuedRequest(writer) => Some(writer),
            _ => None,
        }
    }

    /* Retire the writer regardless of the reported outcome.
     * Origin Rust: *self = if matches!(self, Self::WritingWithQueuedRequest(_)) {
     *             Self::Requested
     *         } else {
     *             Self::Idle
     *         };
     */

    #[cfg_attr(verus_keep_ghost, verus_spec(
        requires old(self).active().is_some(),
        ensures final(self).active().is_none(), final(self).pending() == old(self).pending(),
    ))]
    pub(super) fn complete(&mut self) {
        *self = if matches!(self, Self::WritingWithQueuedRequest(_)) {
            Self::Requested
        } else {
            Self::Idle
        };
    }
}
