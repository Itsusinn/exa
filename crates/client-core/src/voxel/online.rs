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
    Body, GameMode, GroundItem3d, ServerMessage, Snapshot3d, WorldClock, HOTBAR_SLOTS,
    INVENTORY_SLOTS,
};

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
    transfer: transfer::Transfer,
    dialogue: dialogue::Dialogue,
}

struct Published {
    scene: PreparedScene,
    notices: Notices,
    private: Option<Box<PrivateSnapshot>>,
    prediction: Option<driving::Prediction>,
    pause: Option<driving::Pause>,
}

pub struct Online {
    source: Recipient,
    failed: bool,
    login_clock: Option<(GameMode, WorldClock)>,
    catalog_received: bool,
    ground: GroundCache,
    published: Option<Published>,
    streams: Option<Streams>,
}

impl Online {
    pub fn source(&self) -> Recipient {
        self.source
    }
    pub fn failed(&self) -> bool {
        self.failed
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
        self.published.as_ref()?.private.as_deref()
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
        self.published.as_ref()?.pause
    }
    pub fn allows_input(&self) -> bool {
        !self.failed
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
                failed: false,
                login_clock: None,
                catalog_received: false,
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
        if state.failed {
            return Err(Error::Failed);
        }
        op(self).inspect_err(|_| {
            if let Some(state) = self.online.as_mut() {
                state.failed = true;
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
                    if state
                        .login_clock
                        .is_some_and(|(old, floor)| old != *mode || *clock < floor)
                    {
                        return Err(Error::Clock);
                    }
                    if state.login_clock.replace((*mode, *clock)).is_some() {
                        return Ok(());
                    }
                }
                ServerMessage::ItemCatalog(_) => {
                    if state.login_clock.is_none()
                        || state.catalog_received
                        || client.item_registry.is_some()
                    {
                        return Err(Error::Login);
                    }
                    state.catalog_received = true;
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
            if !state.catalog_received {
                return Err(Error::Login);
            }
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

    fn adopt_frame(
        &mut self,
        mut world: Snapshot3d,
        frontier: FrontierSnapshot,
        update: GroundUpdate,
    ) -> Result<Effects, Error> {
        let state = self.online().ok_or(Error::NoWelcome)?;
        let id = state.source.player_id;
        let (mode, floor) = state.login_clock.ok_or(Error::Login)?;
        let items = self.item_registry.as_ref().ok_or(Error::Login)?;
        if self.player_id != id
            || !state.catalog_received
            || self.calendar.is_none_or(|(current, _)| current != mode)
        {
            return Err(Error::Login);
        }
        let tick = frontier.tick;
        if tick == 0 || state.tick().is_some_and(|old| tick != old + 1) || world.seq < self.last_ack
        {
            return Err(Error::Order);
        }
        if frontier.clock.elapsed_ticks() > tick || frontier.clock < floor {
            return Err(Error::Clock);
        }
        // Match player_data's position and motion envelope before replay.
        // Negative Y during a fall is valid. Unbounded Y cannot safely be
        // converted to integer collider endpoints by the shared controller.
        if !world
            .body
            .position
            .into_iter()
            .all(|v| v.abs() <= 1_000_000.)
            || !world.body.velocity.into_iter().all(|v| v.abs() <= 100.)
        {
            return Err(Error::Body);
        }
        if world.inventory.slots.len() != INVENTORY_SLOTS
            || usize::from(world.inventory.selected) >= HOTBAR_SLOTS
        {
            return Err(Error::Inventory);
        }
        if !self.validate_survival(&mut world) {
            return Err(Error::Survival);
        }
        frontier
            .validate_for(mode, id, &world, items)
            .map_err(Error::Frontier)?;
        let scene =
            PreparedScene::new(mode, id, world.body.position, &world.actors, frontier.scene)
                .map_err(Error::Scene)?;
        let prediction = if scene.driven_by(id).is_some() {
            if world.flying {
                return Err(Error::Body);
            }
            Some(driving::Prediction::new(&scene, id, world.body).map_err(Error::Seat)?)
        } else {
            None
        };
        let old_life = self.survival.as_ref().map(|s| s.life);
        let life = world.survival.as_ref().map(|s| s.life);
        let life_changed = old_life != life;
        let state = self.online.as_deref_mut().ok_or(Error::NoWelcome)?;
        let view = frontier.private.as_deref();
        let mut initial = None;
        let mut vehicle = None;
        let mut dialogue = None;
        if let Some(private) = view {
            let generation = life.ok_or(Error::Survival)?.generation;
            if life_changed {
                initial = Some(Streams {
                    transfer: transfer::Transfer::new(id, generation, private, &scene)
                        .map_err(Error::Vehicle)?,
                    dialogue: dialogue::Dialogue::new(&world, &scene, private)
                        .map_err(Error::Dialogue)?,
                });
            } else {
                let streams = state.streams.as_mut().ok_or(Error::Survival)?;
                vehicle = Some(
                    streams
                        .transfer
                        .prepare(private, &scene)
                        .map_err(Error::Vehicle)?,
                );
                dialogue = Some(
                    streams
                        .dialogue
                        .prepare(&world, &scene, private)
                        .map_err(Error::Dialogue)?,
                );
            }
        }
        let ground = state
            .ground
            .prepare(
                state.source,
                tick,
                &update,
                std::mem::take(&mut world.items),
                items,
            )
            .map_err(Error::Ground)?;
        let effect = vehicle
            .as_ref()
            .map_or(transfer::Effect::Unchanged, transfer::Candidate::effect);
        let reset = life_changed || effect.switched();

        // Commit boundary. acknowledge rejects stale seq without mutation.
        // From here onward no fallible validation, callbacks or transport.
        if !inputs::acknowledge(&mut self.pending, &mut self.last_ack, world.seq, reset) {
            return Err(Error::Order);
        }
        if let Some(candidate) = vehicle {
            candidate.adopt();
        }
        let events = dialogue.map(dialogue::Candidate::adopt).unwrap_or_default();
        if life_changed || view.is_none() {
            state.streams = initial;
        }
        ground.adopt();
        let ground_changed = state.ground.changed_at() == Some(tick);
        state.published = Some(Published {
            scene,
            notices: frontier.notices,
            private: frontier.private,
            prediction,
            pause: None,
        });
        state.login_clock = Some((mode, frontier.clock));
        self.calendar = Some((mode, frontier.clock));
        if life_changed && self.ready {
            self.spawn_rotation = [0.0, -0.1];
        }
        self.publish_snapshot(world);
        Ok(Effects {
            vehicle: effect,
            dialogue: events,
            life_changed,
            reset_interpolation: reset,
            ground_changed,
        })
    }
}
