//! Connection-scoped request counters advance only after a successful enqueue.
use super::{ClientMessage, Transport};

/// Independent streams on one transport. Only crafting starts over on succession.
#[derive(Default)]
pub(super) struct RequestIds {
    pub(super) needs: Sequence,
    pub(super) craft: Sequence,
    pub(super) unit: Sequence,
    pub(super) utility: Sequence,
    pub(super) assembly: Sequence,
    pub(super) distillation: Sequence,
    pub(super) pipe: Sequence,
}

#[derive(Default)]
pub(super) struct Sequence(u64);

impl Sequence {
    pub(super) fn last(&self) -> u64 {
        self.0
    }

    pub(super) fn observe(&mut self, watermark: u64) {
        self.0 = self.0.max(watermark);
    }

    pub(super) fn exhausted(&self) -> bool {
        self.next_after(0).is_none()
    }

    fn next_after(&self, watermark: u64) -> Option<u64> {
        self.0
            .max(watermark)
            .checked_add(1)
            .filter(|id| *id <= i64::MAX as u64)
    }

    pub(super) fn prepare<'a>(&'a mut self, wire: &'a dyn Transport) -> Option<Prepared<'a>> {
        self.prepare_after(wire, 0)
    }

    pub(super) fn prepare_after<'a>(
        &'a mut self,
        wire: &'a dyn Transport,
        watermark: u64,
    ) -> Option<Prepared<'a>> {
        Some(Prepared {
            id: self.next_after(watermark)?,
            sequence: self,
            wire,
        })
    }
}

/// Dropping a candidate (including on validation failure) leaves the stream untouched.
pub(super) struct Prepared<'a> {
    id: u64,
    sequence: &'a mut Sequence,
    wire: &'a dyn Transport,
}

impl Prepared<'_> {
    pub(super) fn id(&self) -> u64 {
        self.id
    }

    pub(super) fn send(self, message: ClientMessage) -> Result<u64, String> {
        self.wire.send(message)?;
        self.sequence.0 = self.id;
        Ok(self.id)
    }
}
