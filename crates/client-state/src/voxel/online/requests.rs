use super::{dialogue, transfer, Client3d, Streams, WorldPhase};
use exa_protocol::{
    community::Request,
    frontier::private::{PageRequest, Selection},
    vehicle::{VehicleAction, VehicleRequest},
};

/// Retain the original owner and exact action, including any displayed
/// inventory and target revisions. Tag the click with its connection too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleClick {
    pub player_id: u32,
    pub generation: u32,
    pub action: VehicleAction,
    pub rotation: [f32; 2],
}

#[derive(Debug, PartialEq, Eq)]
pub enum SubmitError {
    Unavailable,
    Stale,
    Vehicle(transfer::SubmitError),
    Dialogue(dialogue::SubmitError),
}

impl Client3d {
    fn streams_mut(&mut self, connection: u64) -> Result<&mut Streams, SubmitError> {
        if self.phase() != WorldPhase::Playing {
            return Err(SubmitError::Unavailable);
        }
        let state = self
            .online
            .as_deref_mut()
            .filter(|s| !s.failed())
            .ok_or(SubmitError::Unavailable)?;
        if connection != state.source.connection {
            return Err(SubmitError::Stale);
        }
        state.streams.as_mut().ok_or(SubmitError::Unavailable)
    }

    pub fn request_vehicle(
        &mut self,
        connection: u64,
        click: VehicleClick,
        send: impl FnOnce(VehicleRequest) -> Result<(), String>,
    ) -> Result<VehicleRequest, SubmitError> {
        let view = self
            .online()
            .and_then(|s| s.private())
            .ok_or(SubmitError::Unavailable)?;
        if (click.player_id, click.generation) != (view.player_id, view.generation) {
            return Err(SubmitError::Stale);
        }
        match click.action {
            VehicleAction::Operate { target, .. } if !matches!(&view.selection, Some(Selection::Vehicle(cargo)) if cargo.target == target) => {
                return Err(SubmitError::Stale)
            }
            VehicleAction::Operate {
                inventory_revision, ..
            }
            | VehicleAction::PlaceFrame {
                inventory_revision, ..
            } if inventory_revision != self.inventory.revision => return Err(SubmitError::Stale),
            _ => {}
        }
        self.streams_mut(connection)?
            .transfer
            .submit(click.action, click.rotation, |request| {
                send(request)?;
                Ok(request)
            })
            .map_err(SubmitError::Vehicle)
    }

    pub fn request_resident(
        &mut self,
        connection: u64,
        click: dialogue::Interaction,
        send: impl FnOnce(Request) -> Result<(), String>,
    ) -> Result<Request, SubmitError> {
        self.streams_mut(connection)?
            .dialogue
            .submit(click, send)
            .map_err(SubmitError::Dialogue)
    }

    pub fn request_page(
        &mut self,
        connection: u64,
        turn: dialogue::PageTurn,
        send: impl FnOnce(PageRequest) -> Result<(), String>,
    ) -> Result<PageRequest, SubmitError> {
        self.streams_mut(connection)?
            .dialogue
            .submit_page(turn, send)
            .map_err(SubmitError::Dialogue)
    }
}
