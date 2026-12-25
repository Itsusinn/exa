//! The authority is the only live producer. Never wait for queue space or
//! retry a command to recover its reply. Only unsent terrain can be replanned.
use super::{player::Connection, ServerMessage, VoxelWorld, SECTIONS_PER_COLUMN};
use anyhow::{ensure, Context, Result};
use tokio::sync::{mpsc, oneshot};

pub(super) const PREVIEW_RESERVE: usize = SECTIONS_PER_COLUMN + 4;

type Queue = mpsc::Sender<ServerMessage>;

impl VoxelWorld {
    /// Wake the connection even if a full QUIC window blocks the current write.
    /// The queue itself may still hold messages when the session ends.
    pub(crate) fn watch_disconnect(&mut self, id: u32) -> oneshot::Receiver<()> {
        let (tx, rx) = oneshot::channel();
        self.players
            .get_mut(&id)
            .expect("registered player")
            .connection
            .disconnect = Some(tx);
        rx
    }

    pub(crate) fn send_required(&mut self, id: u32, message: ServerMessage) {
        if let Some(p) = self.players.get(&id) {
            if let Err(error) = p.connection.queue_required(message) {
                self.delivery_failed(id, error);
            }
        }
    }

    // Broadcast callers defer removal until every recipient has seen the same scene.
    pub(super) fn delivery_failed(&mut self, id: u32, error: anyhow::Error) {
        tracing::warn!(player_id=id, tick=self.tick, error=%error, "live delivery failed; disconnecting peer");
        if let Some(p) = self.players.get_mut(&id) {
            // Even a rejected driver parking transaction must end the transport.
            if let Some(stop) = p.connection.disconnect.take() {
                let _ = stop.send(());
            }
        }
        self.unregister_player(id);
    }
}

impl Connection {
    pub(super) fn queue_required(&self, message: ServerMessage) -> Result<()> {
        self.tx
            .try_send(message)
            .map_err(|e| anyhow::anyhow!("live queue: {e}"))
    }

    // Leave half the production queue for replies and snapshots. Small
    // channels can still fit one column and two live messages.
    pub(super) fn near_budget(&self) -> usize {
        let capacity = self.tx.max_capacity();
        let reserve = (capacity / 2)
            .min(capacity.saturating_sub(SECTIONS_PER_COLUMN))
            .max(2);
        self.tx
            .capacity()
            .saturating_sub(reserve)
            .min(SECTIONS_PER_COLUMN)
    }

    pub(super) fn preview_ready(&self) -> bool {
        !self.tx.is_closed()
            && self.tx.capacity() > PREVIEW_RESERVE
            && self
                .distant_tx
                .as_ref()
                .is_some_and(|tx| !tx.is_closed() && tx.capacity() > 0)
    }
}

/// Reserve before producing a column or publishing any part of a snapshot.
/// A full queue defers a new column, but fails a required snapshot.
pub(super) struct Batch<'a> {
    tx: &'a Queue,
    permits: mpsc::PermitIterator<'a, ServerMessage>,
}

impl<'a> Batch<'a> {
    pub(super) fn reserve(tx: &'a Queue, count: usize) -> Result<Self> {
        let permits = tx
            .try_reserve_many(count)
            .with_context(|| format!("cannot reserve {count} live messages"))?;
        ensure!(!tx.is_closed(), "closed live queue");
        Ok(Self { tx, permits })
    }

    pub(super) fn send(self, messages: impl Iterator<Item = ServerMessage>) -> Result<()> {
        let count = self.permits.len();
        ensure!(
            messages.size_hint() == (count, Some(count)),
            "incorrect batch size"
        );
        for (permit, message) in self.permits.zip(messages) {
            permit.send(message);
        }
        ensure!(!self.tx.is_closed(), "disconnected during enqueue");
        Ok(())
    }
}

// Unsent subscription changes and display-only tiles are derived again from
// the current view. Never advance a cursor or debit credit on failure.
#[must_use]
pub(super) fn try_stream(tx: &Queue, message: ServerMessage) -> bool {
    tx.try_send(message).is_ok()
}
