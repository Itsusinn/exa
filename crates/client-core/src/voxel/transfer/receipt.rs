//! Match an acknowledged action against its result and the live driver binding.
//! Request ordering and repeated echoes belong to the owning transfer stream.

use super::{same_seat, Effect, FrameError, PreparedScene};
use exa_protocol::vehicle::{VehicleAction, VehicleOperation, VehicleResult, VehicleTarget};

// Text is presentation only. Retain the semantic fields to detect a rewritten
// receipt even while another request is pending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Receipt {
    pub(super) number: u64,
    success: bool,
    id: Option<u64>,
    revision: Option<u64>,
}

impl Receipt {
    pub(super) fn read(result: &VehicleResult) -> Result<Self, FrameError> {
        if !result.valid() {
            return Err(FrameError::InvalidResult);
        }
        Ok(Self {
            number: result.request_id,
            success: result.success,
            id: result.id,
            revision: result.revision,
        })
    }

    pub(super) fn resolve(
        self,
        action: VehicleAction,
        before: Option<VehicleTarget>,
        after: Option<VehicleTarget>,
        scene: &PreparedScene,
    ) -> Result<Effect, FrameError> {
        use VehicleAction::*;
        // Only a successful placement gets its identity from the server.
        let creates = self.success && matches!(action, PlaceFrame { .. });
        if !creates && self.id != action.requested_id() {
            return Err(FrameError::ConflictingResult(self.number));
        }
        match (self.success, action) {
            (true, Board { target }) => self.board(target, before, after),
            (true, Leave { id }) => self.leave(id, before, after, scene),
            _ => {
                same_seat(before, after)?;
                self.without_switch(action, before.is_some())
            }
        }
    }

    fn without_switch(self, action: VehicleAction, driving: bool) -> Result<Effect, FrameError> {
        use VehicleAction::*;
        let conflict = FrameError::ConflictingResult(self.number);
        if !self.success {
            // Close always succeeds for an accepted envelope.
            if self.revision.is_some() || action == Close {
                return Err(conflict);
            }
            return Ok(Effect::Rejected);
        }
        if driving && action != Close {
            return Err(conflict);
        }
        let valid = match action {
            Close
            | Operate {
                operation: VehicleOperation::RecoverFrame,
                ..
            } => self.revision.is_none(),
            Inspect { .. } => self.revision.is_some(),
            PlaceFrame { .. } => self.id.is_some() && self.revision == Some(1),
            Operate { target, .. } => self.revision == Some(target.revision + 1),
            Board { .. } | Leave { .. } => false,
        };
        valid.then_some(Effect::Completed).ok_or(conflict)
    }

    fn board(
        self,
        target: VehicleTarget,
        before: Option<VehicleTarget>,
        after: Option<VehicleTarget>,
    ) -> Result<Effect, FrameError> {
        // The receipt records the exact commit. The driver may have moved since.
        if before.is_some() || self.revision != Some(target.revision + 1) {
            return Err(FrameError::ConflictingResult(self.number));
        }
        if !after.is_some_and(|v| v.id == target.id && v.revision > target.revision) {
            return Err(FrameError::Binding);
        }
        Ok(Effect::Boarded(target.id))
    }

    fn leave(
        self,
        id: u64,
        before: Option<VehicleTarget>,
        after: Option<VehicleTarget>,
        scene: &PreparedScene,
    ) -> Result<Effect, FrameError> {
        if after.is_some() {
            return Err(FrameError::Binding);
        }
        // Drive ticks may have advanced the revision while waiting.
        let conflict = FrameError::ConflictingResult(self.number);
        let Some(revision) = self.revision else {
            return Err(conflict);
        };
        if !before.is_some_and(|v| v.id == id && v.revision < revision) {
            return Err(conflict);
        }
        // A subsequent transaction may already have removed the car
        // or seated somebody else. The latter spends another revision.
        if scene.vehicle(id).is_some_and(|(row, _)| {
            row.target.revision < revision
                || (row.target.revision == revision && row.driver.is_some())
        }) {
            return Err(conflict);
        }
        Ok(Effect::Left(id))
    }
}
