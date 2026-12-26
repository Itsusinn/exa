//! Ordered, source-tagged reception. Only the transport can establish the
//! provenance of Welcome, the catalog and all three parts of a world frame.
//! Disconnect on any current-source error. Retired sources are inert.
use super::{inputs, transfer, Client3d, WorldPhase};
use crate::{
    frontier::{self, dialogue, driving, PreparedScene},
    ground::{self, GroundCache, Recipient},
};
use exa_protocol::{
    frontier::{
        frame::{self, FrontierSnapshot},
        ground::{GroundPage, GroundState, GroundUpdate},
        notices::Notices,
        private::PrivateSnapshot,
    },
    Body, GameMode, GroundItem3d, ServerMessage, Snapshot3d, WorldClock,
};

mod adoption;
mod movement;
mod requests;
pub use requests::{SubmitError, VehicleClick};
#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    NoWelcome,
    WrongSource,
    Failed,
    Login,
    Order,
    Clock,
    Survival,
    Body,
    Inventory,
    Frontier(frame::Error),
    Scene(frontier::Error),
    Seat(driving::BindError),
    Vehicle(transfer::FrameError),
    Dialogue(dialogue::FrameError),
    Ground(ground::Error),
}

/// Consume once, before polling another message. Waiting and Unchanged
/// carry no new vehicle notification. Read the receipt from private().
#[derive(Debug, PartialEq)]
#[must_use]
pub struct Effects {
    pub vehicle: transfer::Effect,
    pub dialogue: dialogue::Effects,
    pub life_changed: bool,
    pub reset_interpolation: bool,
    pub ground_changed: bool,
}

struct Streams {
    private: Box<PrivateSnapshot>,
    transfer: transfer::Transfer,
    dialogue: dialogue::Dialogue,
}

struct Published {
    scene: PreparedScene,
    notices: Notices,
    prediction: Option<driving::Prediction>,
}

// Only the first clock is published immediately. Later syncs raise the
// minimum for the next complete frame without changing the visible calendar.
enum Reception {
    AwaitClock,
    AwaitItems(GameMode, WorldClock),
    Streaming(GameMode, WorldClock),
    Failed,
}

impl Reception {
    fn sync(&mut self, mode: GameMode, clock: WorldClock) -> Result<(), Error> {
        match self {
            Self::AwaitClock => *self = Self::AwaitItems(mode, clock),
            Self::AwaitItems(current, floor) | Self::Streaming(current, floor) => {
                if mode != *current || clock < *floor {
                    return Err(Error::Clock);
                }
                *floor = clock;
            }
            Self::Failed => return Err(Error::Failed),
        }
        Ok(())
    }

    fn accept_items(&mut self) -> Result<(), Error> {
        let Self::AwaitItems(mode, clock) = *self else {
            return Err(Error::Login);
        };
        *self = Self::Streaming(mode, clock);
        Ok(())
    }

    fn frame_floor(&self) -> Result<(GameMode, WorldClock), Error> {
        match *self {
            Self::Streaming(mode, clock) => Ok((mode, clock)),
            _ => Err(Error::Login),
        }
    }
}

pub struct Online {
    source: Recipient,
    reception: Reception,
    ground: GroundCache,
    published: Option<Published>,
    streams: Option<Streams>,
}

impl Online {
    pub fn source(&self) -> Recipient {
        self.source
    }
    pub fn failed(&self) -> bool {
        matches!(self.reception, Reception::Failed)
    }
    pub fn ground_state(&self) -> Option<GroundState> {
        self.ground.state()
    }
    pub fn tick(&self) -> Option<u64> {
        self.ground_state().map(|state| state.tick)
    }
    pub fn ground_changed_at(&self) -> Option<u64> {
        self.ground.changed_at()
    }
    pub fn scene(&self) -> Option<&PreparedScene> {
        Some(&self.published.as_ref()?.scene)
    }
    pub fn notices(&self) -> Option<&Notices> {
        Some(&self.published.as_ref()?.notices)
    }
    pub fn private(&self) -> Option<&PrivateSnapshot> {
        Some(&self.streams.as_ref()?.private)
    }
    pub fn transfer(&self) -> Option<&transfer::Transfer> {
        Some(&self.streams.as_ref()?.transfer)
    }
    pub fn dialogue(&self) -> Option<&dialogue::Dialogue> {
        Some(&self.streams.as_ref()?.dialogue)
    }
    pub fn prediction(&self) -> Option<&driving::Prediction> {
        self.published.as_ref()?.prediction.as_ref()
    }
    pub fn pause(&self) -> Option<driving::Pause> {
        self.prediction()?.pause()
    }
    pub fn allows_input(&self) -> bool {
        !self.failed()
            && self.published.is_some()
            && self.transfer().is_none_or(transfer::Transfer::allows_input)
    }
}

impl Client3d {
    pub fn online(&self) -> Option<&Online> {
        self.online.as_deref()
    }

    pub fn authoritative_body(&self) -> Body {
        self.authoritative_body
    }

    pub fn last_ack(&self) -> u32 {
        self.last_ack
    }

    /// Presentation, placement and extension consumers share this slice.
    /// Only the legacy/offline path populates items.
    pub fn ground_items(&self) -> &[GroundItem3d] {
        self.online()
            .map_or(self.items.as_slice(), |s| s.ground.rows())
    }

    /// Query membership and occupancy using only the current published frame.
    pub fn ground_view(&self) -> ground::GroundView<'_> {
        match self.online() {
            Some(state) => state.ground.view(),
            None => ground::GroundView::unindexed(&self.items),
        }
    }

    /// Call instead of apply(Welcome3d) for each genuine online Welcome,
    /// including a repeated Welcome on the same transport. Allocate increasing
    /// local connection numbers at the source, never at dequeue time.
    pub fn begin_online(
        &mut self,
        connection: u64,
        player_id: u32,
        rotation: [f32; 2],
    ) -> Result<(), Error> {
        if self
            .online()
            .is_some_and(|s| connection <= s.source.connection)
        {
            return Err(Error::WrongSource);
        }
        if !(rotation[0].abs() <= std::f32::consts::TAU && rotation[1].abs() <= 1.5) {
            return Err(Error::Login);
        }
        let source = Recipient {
            connection,
            player_id,
        };
        let ground = GroundCache::new(source).map_err(Error::Ground)?;
        *self = Self {
            player_id,
            spawn_rotation: rotation,
            online: Some(Box::new(Online {
                source,
                reception: Reception::AwaitClock,
                ground,
                published: None,
                streams: None,
            })),
            ..Self::default()
        };
        Ok(())
    }

    fn receive<T>(
        &mut self,
        connection: u64,
        op: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let state = self.online().ok_or(Error::NoWelcome)?;
        if state.source.connection != connection {
            return Err(Error::WrongSource);
        }
        if state.failed() {
            return Err(Error::Failed);
        }
        op(self).inspect_err(|_| {
            if let Some(state) = self.online.as_mut() {
                state.reception = Reception::Failed;
            }
        })
    }

    /// Dispatch one ordered message after Welcome. Only a complete world
    /// publishes effects. A staged page cannot make the model ready.
    pub fn receive_online(
        &mut self,
        connection: u64,
        message: ServerMessage,
    ) -> Result<Option<Effects>, Error> {
        match message {
            ServerMessage::World3d(frame) => self
                .receive_world(connection, frame.snapshot, frame.frontier, frame.ground)
                .map(Some),
            ServerMessage::GroundPage(page) => {
                self.receive_ground_page(connection, page)?;
                Ok(None)
            }
            other => {
                self.receive_aux(connection, other)?;
                Ok(None)
            }
        }
    }

    /// ClockSync establishes mode before ItemCatalog. Later clock messages
    /// constrain the next frame without publishing its calendar early.
    pub fn receive_aux(&mut self, connection: u64, message: ServerMessage) -> Result<(), Error> {
        self.receive(connection, |client| {
            let state = client.online.as_deref_mut().ok_or(Error::NoWelcome)?;
            match &message {
                ServerMessage::Welcome3d { .. }
                | ServerMessage::World3d(_)
                | ServerMessage::GroundPage(_) => return Err(Error::Login),
                ServerMessage::ClockSync { mode, clock } => {
                    let first = matches!(state.reception, Reception::AwaitClock);
                    state.reception.sync(*mode, *clock)?;
                    if !first {
                        return Ok(());
                    }
                }
                ServerMessage::ItemCatalog(_) => {
                    if client.item_registry.is_some() {
                        return Err(Error::Login);
                    }
                    state.reception.accept_items()?;
                }
                ServerMessage::RecipeCatalog(_)
                    if state.published.is_some()
                        || !matches!(client.recipes, super::crafting::Catalog::AwaitRecipes) =>
                {
                    return Err(Error::Login)
                }
                _ => {}
            }
            let before = client.revision;
            client.apply_message(message);
            if before != client.revision && !client.pending.is_empty() {
                client.replay_online();
            }
            Ok(())
        })
    }

    pub fn receive_ground_page(&mut self, connection: u64, page: GroundPage) -> Result<(), Error> {
        self.receive(connection, |client| {
            let state = client.online.as_deref_mut().ok_or(Error::NoWelcome)?;
            state.reception.frame_floor()?;
            let items = client.item_registry.as_ref().ok_or(Error::Login)?;
            state
                .ground
                .stage(state.source, page, items)
                .map_err(Error::Ground)
        })
    }

    pub fn receive_world(
        &mut self,
        connection: u64,
        world: Snapshot3d,
        frontier: FrontierSnapshot,
        ground: GroundUpdate,
    ) -> Result<Effects, Error> {
        self.receive(connection, |client| {
            client.adopt_frame(world, frontier, ground)
        })
    }
}
