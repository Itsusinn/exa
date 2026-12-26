//! Revalidate scope, connection and character before handing a command to the session.
use super::{crafting, inventory, Flow, Host, Scope};
use exa_client_session::session::{
    ActionFailure, EditFailure, Interaction, PageTurn, SubmitError, SubmittedEdit, VehicleClick,
};
use exa_protocol::PlayerInput;

pub enum Command {
    Chat(String),
    SelectSlot(u8),
    Inventory(inventory::Action),
    Craft(crafting::Action),
    EditBlock { yaw: f32, pitch: f32, place: bool },
    NewCharacter,
    Vehicle(u64, VehicleClick),
    Resident(u64, Interaction),
    Page(u64, PageTurn),
}

#[derive(Debug, PartialEq, Eq)]
pub enum CommandError {
    Stale,
    Unavailable,
    InvalidRotation,
    NotSent(String),
    UnreadReply,
    Craft(exa_client_session::session::CraftFailure),
    Frontier(SubmitError),
}

impl From<ActionFailure> for CommandError {
    fn from(error: ActionFailure) -> Self {
        match error {
            ActionFailure::Unavailable => Self::Unavailable,
            ActionFailure::NotSent(reason) => Self::NotSent(reason),
        }
    }
}

pub(crate) enum DispatchFailure {
    Command(CommandError),
    Edit(EditFailure),
}

impl From<CommandError> for DispatchFailure {
    fn from(error: CommandError) -> Self {
        Self::Command(error)
    }
}

impl From<DispatchFailure> for CommandError {
    fn from(error: DispatchFailure) -> Self {
        match error {
            DispatchFailure::Command(error) => error,
            DispatchFailure::Edit(reason) => ActionFailure::from(reason).into(),
        }
    }
}

impl Host {
    /// Indicates handoff to Session. Later frames publish authoritative outcomes.
    pub fn dispatch(&mut self, scope: Scope, command: Command) -> Result<(), CommandError> {
        self.dispatch_with_edit(scope, command)
            .map(|_| ())
            .map_err(Into::into)
    }

    pub(crate) fn dispatch_with_edit(
        &mut self,
        scope: Scope,
        command: Command,
    ) -> Result<Option<SubmittedEdit>, DispatchFailure> {
        use CommandError::*;
        if self.scope != scope {
            return Err(Stale.into());
        }
        if self.flow != Flow::World || !self.session.connected() || self.seat_pending() {
            return Err(Unavailable.into());
        }
        self.cancel_preview();
        self.session.flush_container_close().map_err(NotSent)?;
        match command {
            Command::NewCharacter => {
                self.session
                    .new_character()
                    .then_some(())
                    .ok_or(Unavailable)?;
            }
            _ if self.session.model.dead() => return Err(Unavailable.into()),
            Command::Inventory(action) => self.submit_inventory(action)?,
            Command::Craft(action) => self.submit_craft(action)?,
            Command::Chat(text) => self.session.chat(text),
            Command::SelectSlot(slot) => self.select_slot(slot)?,
            Command::EditBlock { yaw, pitch, place } => {
                if self.session.pipe_mode()
                    || !self.industry.selection_ready(&self.session)
                    || self.session.model.hp <= 0
                {
                    return Err(Unavailable.into());
                }
                if !PlayerInput::valid_view(yaw, pitch) {
                    return Err(InvalidRotation.into());
                }
                let sent = self.session.try_edit(yaw, pitch, place);
                self.crafting.refresh(&self.session);
                return sent.map(Some).map_err(DispatchFailure::Edit);
            }
            Command::Vehicle(..) if self.events.vehicle.is_some() => return Err(UnreadReply.into()),
            Command::Resident(..) if self.events.resident.is_some() => {
                return Err(UnreadReply.into())
            }
            Command::Page(..) if self.events.page.is_some() => return Err(UnreadReply.into()),
            Command::Vehicle(source, click) => {
                self.session
                    .request_vehicle(source, click)
                    .map_err(Frontier)?;
                if self.seat_pending() {
                    self.release_controls();
                    self.movement.sync(&self.session);
                }
            }
            Command::Resident(source, click) => {
                self.session
                    .request_resident(source, click)
                    .map_err(Frontier)?;
            }
            Command::Page(source, turn) => {
                self.session.request_page(source, turn).map_err(Frontier)?;
            }
        }
        Ok(None)
    }
}
