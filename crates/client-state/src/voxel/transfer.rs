//! One vehicle stream per living survival character on one connection.
//! The session authenticates and orders frames, checks FrontierSnapshot::validate_for,
//! and supplies its private view and PreparedScene together. Drop this stream on
//! death, generation change or disconnect, even if the next player ID is identical.

use crate::frontier::PreparedScene;
use exa_protocol::{
    frontier::private::{PrivateSnapshot, Selection},
    vehicle::{VehicleAction, VehicleRequest, VehicleTarget},
};
use receipt::Receipt;

mod receipt;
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

    /// Only the enqueued action can explain a new receipt. An echo must
    /// preserve every semantic field, even while a later request is pending.
    fn matching_reply(
        &self,
        incoming: Option<Receipt>,
    ) -> Result<Option<(Receipt, VehicleAction)>, FrameError> {
        let Some(reply) = incoming else {
            return Ok(None);
        };
        if let Some(request) = self.pending.filter(|r| r.request_id == reply.number) {
            return Ok(Some((reply, request.action)));
        }
        match self.last {
            Some(last) if last == reply => Ok(None),
            Some(last) if last.number == reply.number => {
                Err(FrameError::ConflictingResult(reply.number))
            }
            _ => Err(FrameError::UnexpectedRequest(reply.number)),
        }
    }

    /// Same live connection and generation only. Never acknowledge an input
    /// or publish any part of the world if this check fails.
    pub fn prepare(
        &mut self,
        private: &PrivateSnapshot,
        scene: &PreparedScene,
    ) -> Result<Candidate<'_>, FrameError> {
        let mut next = Self::new(self.player, self.generation, private, scene)?;
        let effect = if let Some((reply, action)) = self.matching_reply(next.last)? {
            reply.resolve(action, self.driving, next.driving, scene)?
        } else {
            // An omitted or repeated receipt cannot authorize a switch or
            // release a pending request, even if the selection has changed.
            same_seat(self.driving, next.driving)?;
            next.last = self.last;
            next.pending = self.pending;
            if self.pending.is_some() {
                Effect::Waiting
            } else {
                Effect::Unchanged
            }
        };
        Ok(Candidate {
            current: self,
            next,
            effect,
        })
    }
}
