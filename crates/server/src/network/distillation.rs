//! A separate, single-slot design worker. Cancellation never releases the slot
//! until the blocking calculation has actually returned.
use exa_protocol::{DistillationCommand, DistillationReply};
use std::collections::HashMap;

mod delivery;
mod session;
mod worker;

use delivery::Delivery;
use session::Session;
use worker::Slot;

#[derive(Default)]
pub(super) struct DesignService {
    // Keep only the replay cache. Both immediate and background results go
    // through the authority's live queue for this exact connection ID.
    sessions: HashMap<u32, Session>,
    slot: Slot,
}

impl DesignService {
    pub(super) fn register(&mut self, player: u32) {
        self.sessions.insert(player, Session::default());
    }

    pub(super) fn unregister(&mut self, player: u32) {
        self.sessions.remove(&player);
        self.slot.cancel_for(player, None);
    }

    pub(super) fn command(
        &mut self,
        player: u32,
        command: DistillationCommand,
    ) -> Option<DistillationReply> {
        let request = match &command {
            DistillationCommand::Calculate { request_id, .. }
            | DistillationCommand::Cancel { request_id } => *request_id,
        };
        if request == 0 || request > i64::MAX as u64 {
            return None;
        }
        let session = self.sessions.get_mut(&player)?;
        Some(match command {
            DistillationCommand::Calculate { spec, .. } => {
                session.calculate(&mut self.slot, player, request, spec)
            }
            DistillationCommand::Cancel { .. } => session.cancel(&mut self.slot, player, request),
        })
    }

    /// Called on the server tick, but only awaits an already-finished handle.
    pub(super) async fn poll(&mut self) -> Option<(u32, DistillationReply)> {
        let (delivery, result) = self.slot.poll().await?;
        /* Pass the actual session key and last reply. Only a returned result reaches publish.
         * Origin Rust: let Delivery::Running {
         *             player, request, ..
         *         } = job.delivery
         *         else {
         *             return;
         *         };
         *         let Some(latest) = self
         *             .sessions
         *             .get(&player)
         *             .and_then(|session| session.latest.as_ref())
         *         else {
         *             return;
         *         };
         *         if latest.request_id != request || latest.status != DistillationStatus::Running {
         *             return;
         *         }
         */
        let latest = match &delivery {
            Delivery::Running { player, .. } => self
                .sessions
                .get_key_value(player)
                .and_then(|(&owner, session)| session.latest.as_ref().map(|last| (owner, last))),
            Delivery::Cancelling => None,
        };
        let (player, request, result) = delivery.finish(latest, result)?;
        let session = self.sessions.get_mut(&player)?;
        Some((player, session.complete(request, result)))
    }

    pub(super) async fn shutdown(&mut self) {
        self.sessions.clear();
        self.slot.shutdown().await;
    }
}

#[cfg(test)]
mod tests;
