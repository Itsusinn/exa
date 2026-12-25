//! One vehicle stream per living survival character on one connection.
//! The session authenticates and orders frames, checks FrontierSnapshot::validate_for,
//! and supplies its private view and PreparedScene together. Drop this stream on
//! death, generation change or disconnect, even if the next player ID is identical.

use crate::frontier::PreparedScene;
use exa_protocol::{
    frontier::private::{PrivateSnapshot, Selection},
    vehicle::{VehicleAction, VehicleOperation, VehicleRequest, VehicleResult, VehicleTarget},
};

#[cfg(test)]
mod tests;

const MAX: u64 = i64::MAX as u64;

#[derive(Debug, PartialEq, Eq)]
pub enum SubmitError {
    Busy,
    Exhausted,
    WrongTarget,
    Invalid,
    Transport(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum FrameError {
    Recipient,
    InvalidResult,
    UnexpectedRequest(u64),
    ConflictingResult(u64),
    Binding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Unchanged,
    Waiting,
    Rejected,
    Completed,
    Boarded(u64),
    Left(u64),
}

impl Effect {
    /// Pass this OR life_changed to inputs::acknowledge and reset interpolation
    /// on a switch. Only life_changed affects spawn rotation.
    pub fn switched(self) -> bool {
        matches!(self, Self::Boarded(_) | Self::Left(_))
    }
}

// Text is presentation only. Retain the semantic fields to detect a rewritten
// receipt even while another request is pending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Receipt {
    number: u64,
    success: bool,
    id: Option<u64>,
    revision: Option<u64>,
}

impl Receipt {
    fn read(result: &VehicleResult) -> Result<Self, FrameError> {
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

    fn resolve(
        self,
        action: VehicleAction,
        before: Option<VehicleTarget>,
        after: Option<VehicleTarget>,
        scene: &PreparedScene,
    ) -> Result<Effect, FrameError> {
        use VehicleAction::*;
        let conflict = FrameError::ConflictingResult(self.number);
        let requested = match action {
            Inspect { id } | Leave { id } => Some(id),
            Board { target } | Operate { target, .. } => Some(target.id),
            PlaceFrame { .. } | Close => None,
        };
        let creates = self.success && matches!(action, PlaceFrame { .. });
        if !creates && self.id != requested {
            return Err(conflict);
        }
        if !self.success || !matches!(action, Board { .. } | Leave { .. }) {
            same_seat(before, after)?;
        }
        if !self.success {
            // Close always succeeds for an accepted envelope.
            if self.revision.is_some() || action == Close {
                return Err(conflict);
            }
            return Ok(Effect::Rejected);
        }
        if before.is_some() && !matches!(action, Leave { .. } | Close) {
            return Err(conflict);
        }
        match action {
            Board { target } => {
                if self.revision != Some(target.revision + 1) {
                    return Err(conflict);
                }
                if !after.is_some_and(|v| v.id == target.id && v.revision > target.revision) {
                    return Err(FrameError::Binding);
                }
                Ok(Effect::Boarded(target.id))
            }
            Leave { id } => {
                if after.is_some() {
                    return Err(FrameError::Binding);
                }
                // Drive ticks may have advanced the revision while waiting.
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
            Close
            | Operate {
                operation: VehicleOperation::RecoverFrame,
                ..
            } if self.revision.is_none() => Ok(Effect::Completed),
            Inspect { .. } if self.revision.is_some() => Ok(Effect::Completed),
            PlaceFrame { .. } if self.id.is_some() && self.revision == Some(1) => {
                Ok(Effect::Completed)
            }
            Operate {
                target, operation, ..
            } if operation != VehicleOperation::RecoverFrame
                && self.revision == Some(target.revision + 1) =>
            {
                Ok(Effect::Completed)
            }
            _ => Err(conflict),
        }
    }
}

fn same_seat(
    before: Option<VehicleTarget>,
    after: Option<VehicleTarget>,
) -> Result<(), FrameError> {
    match (before, after) {
        (None, None) => Ok(()),
        (Some(a), Some(b)) if a.id == b.id && a.revision <= b.revision => Ok(()),
        _ => Err(FrameError::Binding),
    }
}

#[derive(Debug)]
pub struct Transfer {
    player: u32,
    generation: u32,
    selected: Option<VehicleTarget>,
    driving: Option<VehicleTarget>,
    last: Option<Receipt>,
    pending: Option<VehicleRequest>,
}

/// Holds the stream exclusively without mutating it. Finish all other checks
/// before adopting. Dropping the candidate leaves the entire stream untouched.
#[must_use]
#[derive(Debug)]
pub struct Candidate<'a> {
    current: &'a mut Transfer,
    next: Transfer,
    effect: Effect,
}

impl Candidate<'_> {
    pub fn effect(&self) -> Effect {
        self.effect
    }

    pub fn adopt(self) {
        *self.current = self.next;
    }
}

impl Transfer {
    /// Bootstrap once from a validated frame. A retained receipt seeds the
    /// watermark, never a synthetic switch. Use independent connection/life IDs.
    pub fn new(
        player: u32,
        generation: u32,
        private: &PrivateSnapshot,
        scene: &PreparedScene,
    ) -> Result<Self, FrameError> {
        if scene.receiver() != player
            || generation == 0
            || (private.player_id, private.generation) != (player, generation)
        {
            return Err(FrameError::Recipient);
        }
        let selected = match &private.selection {
            Some(Selection::Vehicle(cargo)) => Some(cargo.target),
            _ => None,
        };
        Ok(Self {
            player,
            generation,
            selected,
            driving: scene.driven_by(player).map(|(row, _)| row.target),
            last: private
                .vehicle_result
                .as_ref()
                .map(Receipt::read)
                .transpose()?,
            pending: None,
        })
    }

    pub fn driving(&self) -> Option<VehicleTarget> {
        self.driving
    }

    pub fn pending(&self) -> Option<&VehicleRequest> {
        self.pending.as_ref()
    }

    /// Peek the envelope for Preview::target without reserving a number.
    /// A pending request owns its number until a matching frame is adopted.
    pub fn next_request_id(&self) -> Option<u64> {
        let last = self.last.map_or(0, |r| r.number);
        (self.pending.is_none() && last < MAX).then_some(last + 1)
    }

    /// Additional gate for inputs::submit only. Keep acknowledging and
    /// replaying the old FIFO against each accepted authoritative frame.
    pub fn allows_input(&self) -> bool {
        !matches!(
            self.pending.map(|r| r.action),
            Some(VehicleAction::Board { .. } | VehicleAction::Leave { .. })
        )
    }

    /// Use the last adopted selection and seat. Never substitute a new target
    /// for the user's intent. Access, inspection history and geometry are server checks.
    pub fn submit<T>(
        &mut self,
        action: VehicleAction,
        [yaw, pitch]: [f32; 2],
        send: impl FnOnce(VehicleRequest) -> Result<T, String>,
    ) -> Result<T, SubmitError> {
        let Some(request_id) = self.next_request_id() else {
            return Err(if self.pending.is_some() {
                SubmitError::Busy
            } else {
                SubmitError::Exhausted
            });
        };
        let request = VehicleRequest {
            player_id: self.player,
            generation: self.generation,
            request_id,
            yaw,
            pitch,
            action,
        };
        if !request.valid() {
            return Err(SubmitError::Invalid);
        }
        match action {
            VehicleAction::Board { target }
                if self.driving.is_some() || self.selected != Some(target) =>
            {
                return Err(SubmitError::WrongTarget);
            }
            VehicleAction::Leave { id } if self.driving.map(|v| v.id) != Some(id) => {
                return Err(SubmitError::WrongTarget);
            }
            _ => {}
        }
        let sent = send(request).map_err(SubmitError::Transport)?;
        self.pending = Some(request);
        Ok(sent)
    }

    /// Same live connection and generation only. Never acknowledge an input
    /// or publish any part of the world if this check fails.
    pub fn prepare(
        &mut self,
        private: &PrivateSnapshot,
        scene: &PreparedScene,
    ) -> Result<Candidate<'_>, FrameError> {
        let mut next = Self::new(self.player, self.generation, private, scene)?;
        let effect = match (next.last, self.pending) {
            (Some(reply), Some(request)) if request.request_id == reply.number => {
                reply.resolve(request.action, self.driving, next.driving, scene)?
            }
            (Some(reply), _) if Some(reply) != self.last => {
                return Err(if self.last.is_some_and(|r| r.number == reply.number) {
                    FrameError::ConflictingResult(reply.number)
                } else {
                    FrameError::UnexpectedRequest(reply.number)
                });
            }
            _ => {
                // The server normally repeats the last result even after
                // selection loss. A missing echo in an otherwise validated
                // private view proves nothing: keep both the watermark and
                // the outstanding request. It cannot authorize a seat change.
                same_seat(self.driving, next.driving)?;
                next.last = self.last;
                next.pending = self.pending;
                if self.pending.is_some() {
                    Effect::Waiting
                } else {
                    Effect::Unchanged
                }
            }
        };
        Ok(Candidate {
            current: self,
            next,
            effect,
        })
    }
}
