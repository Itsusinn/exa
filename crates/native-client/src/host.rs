use crate::terrain;
use exa_client::{
    movement::Movement,
    session::{
        ActionFailure, FrontierEvents, Interaction, Model, PageTurn, Session, SubmitError,
        VehicleClick,
    },
};
use exa_client_core::voxel::WorldPhase;
use exa_protocol::{CharacterLife, GameMode, PlayerInput};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

pub mod crafting;
pub mod design;
pub mod industry;
pub mod inspection;
pub mod inventory;
#[cfg(test)]
mod tests;
pub mod utility;

pub enum Destination {
    Demo,
    Singleplayer {
        save: PathBuf,
        name: String,
        mode: GameMode,
    },
    Multiplayer {
        address: String,
        name: String,
        certificate: String,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Flow {
    #[default]
    Home,
    Entering,
    World,
    Stopping,
    Exited,
}

#[derive(Default)]
enum AfterStop {
    #[default]
    Home,
    Enter(Destination),
    Exit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Boundary {
    generation: u64,
    phase: WorldPhase,
    life: Option<CharacterLife>,
}

/// Save on input sampling and button draw. Invalidate on blur or seat, character or world changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope(u64);

impl Default for Scope {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Valid until the next Host mutation. Use [Frame::render] for renderer inputs.
pub struct Frame<'a> {
    pub flow: Flow,
    pub scope: Scope,
    pub generation: u64,
    pub world: &'a Model,
    pub render_position: [f32; 3],
    pub rotation: [f32; 2],
    pub seat_pending: bool,
    pub frontier_source: Option<u64>,
    pub status: &'a str,
    pub connected: bool,
    pub demo: bool,
    pub local_running: bool,
    pub shutdown_pending: bool,
    pub local_error: bool,
}

// Session status, chat and server feedback contain localized or user-supplied text.
impl std::fmt::Debug for Frame<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frame")
            .field("flow", &self.flow)
            .field("generation", &self.generation)
            .field("connected", &self.connected)
            .field("local_error", &self.local_error)
            .field("shutdown_pending", &self.shutdown_pending)
            .field("local_running", &self.local_running)
            .field("ready", &self.world.ready)
            .field("position", &self.world.body.position)
            .field("inventory_revision", &self.world.inventory.revision)
            .field("pending_inputs", &self.world.pending.len())
            .field("container_error", &!self.world.container_error.is_empty())
            .field(
                "craft_request",
                &self.world.craft_view().map(|view| view.request_id),
            )
            .finish_non_exhaustive()
    }
}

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
    Craft(exa_client::session::CraftFailure),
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

#[derive(Default)]
pub struct Host {
    session: Session,
    inventory: inventory::State,
    industry: industry::State,
    design: design::State,
    inspection: Option<inspection::State>,
    utility: utility::State,
    crafting: crafting::State,
    terrain: terrain::Terrain,
    movement: Movement,
    flow: Flow,
    after_stop: AfterStop,
    scope: Scope,
    rotation: [f32; 2],
    attack: bool,
    pickup: bool,
    events: FrontierEvents,
}

impl Host {
    pub fn with_launcher(launcher: exa_client::local_server::Launcher) -> Self {
        Self {
            session: Session::with_launcher(launcher),
            ..Self::default()
        }
    }

    /// Hand off once after each tick without advancing simulation. Collect releases even after disconnect.
    pub fn update_terrain(
        &mut self,
        upload: impl FnMut(terrain::Ticket, &terrain::Geometry) -> bool,
    ) -> Result<terrain::Frame<'_>, &'static str> {
        self.terrain.update(&mut self.session, upload)
    }

    /// Invalidate all old device resources and deferred callbacks before calling.
    pub fn terrain_device_lost(&mut self) {
        self.terrain.device_lost();
    }

    pub(crate) fn block_target(&self, yaw: f32, pitch: f32) -> Option<[i32; 3]> {
        self.session.block_target(yaw, pitch)
    }

    pub fn frame(&self) -> Frame<'_> {
        let s = &self.session;
        Frame {
            flow: self.flow,
            scope: self.scope,
            generation: s.generation,
            world: &s.model,
            render_position: self.movement.position(),
            rotation: self.rotation,
            seat_pending: self.seat_pending(),
            frontier_source: s.frontier_source(),
            status: &s.status,
            connected: s.connected(),
            demo: s.demo(),
            local_running: s.local_running(),
            shutdown_pending: s.shutdown_pending(),
            local_error: s.local_error,
        }
    }

    pub fn set_identity_path(&mut self, path: PathBuf) -> bool {
        if self.flow != Flow::Home {
            return false;
        }
        self.session.identity_path = path;
        true
    }

    pub fn enter(&mut self, destination: Destination) {
        self.stop(AfterStop::Enter(destination));
    }

    /// Cancel login or a queued world transition.
    pub fn disconnect(&mut self) {
        self.stop(AfterStop::Home);
    }

    /// Continue ticking until Exited or return to Home after a save failure.
    pub fn request_exit(&mut self) {
        self.stop(AfterStop::Exit);
    }

    fn stop(&mut self, next: AfterStop) {
        if self.flow == Flow::Exited || matches!(self.after_stop, AfterStop::Exit) {
            return;
        }
        self.after_stop = next;
        if self.flow == Flow::Stopping {
            return;
        }
        if self.flow != Flow::Home {
            let was_demo = self.session.demo();
            self.session.disconnect();
            if was_demo {
                // Leaving the practice scene is not a connection failure.
                self.session.status.clear();
            }
            self.reset_world();
            self.flow = Flow::Stopping;
        }
        self.finish_stop();
    }

    fn finish_stop(&mut self) {
        if self.session.local_running() || self.session.shutdown_pending() {
            return;
        }
        let next = std::mem::take(&mut self.after_stop);
        // Show the save error first. Allow another explicit exit from home.
        if self.flow == Flow::Stopping && self.session.local_error {
            self.flow = Flow::Home;
            return;
        }
        match next {
            AfterStop::Home => self.flow = Flow::Home,
            AfterStop::Exit => self.flow = Flow::Exited,
            AfterStop::Enter(destination) => {
                match destination {
                    Destination::Demo => {
                        self.session.load_demo();
                        self.session.status = "离线漫游 · 只读".into();
                    }
                    Destination::Singleplayer { save, name, mode } => {
                        self.session.name = name;
                        self.session.start_singleplayer_mode(save, mode);
                    }
                    Destination::Multiplayer {
                        address,
                        name,
                        certificate,
                    } => {
                        self.session.address = address;
                        self.session.name = name;
                        self.session.certificate = certificate;
                        self.session.connect();
                    }
                }
                self.reset_world();
                self.update_flow();
            }
        }
    }

    fn update_flow(&mut self) {
        self.flow = if self.session.model.ready {
            Flow::World
        } else if self.session.shutdown_pending() {
            Flow::Stopping
        } else if self.session.connected() || self.session.local_running() {
            Flow::Entering
        } else {
            Flow::Home
        };
    }

    fn reset_world(&mut self) {
        self.utility = utility::State::default();
        self.industry = industry::State::default();
        self.crafting = crafting::State::default();
        self.inventory = inventory::State::default();
        self.release_controls();
        self.design.clear_summary();
        self.events = FrontierEvents::default();
        self.rotation = self.session.model.spawn_rotation;
        self.movement = Movement::default();
        self.movement.sync(&self.session);
    }

    /// Call immediately on blur or UI takeover even if focus returns before the next frame.
    pub fn release_controls(&mut self) {
        self.close_design();
        self.close_inspection();
        self.close_container();
        self.release_inputs();
    }

    /// Release keys and capture on container entry while keeping the new access request.
    pub(crate) fn release_inputs(&mut self) {
        self.cancel_preview();
        self.utility.close();
        self.cancel_route();
        self.crafting.clear();
        self.inventory.clear();
        self.scope = Scope::default();
        self.attack = false;
        self.pickup = false;
    }

    fn boundary(&self) -> Boundary {
        let model = &self.session.model;
        Boundary {
            generation: self.session.generation,
            phase: model.phase(),
            life: model.survival.as_ref().map(|s| s.life),
        }
    }

    fn seat_pending(&self) -> bool {
        self.session
            .model
            .online()
            .and_then(|s| s.transfer())
            .is_some_and(|t| !t.allows_input())
    }

    /// Call once per displayed frame. None preserves view and sends neutral input. F/G send rising edges only.
    pub fn tick(&mut self, elapsed: f32, controls: Option<(Scope, PlayerInput)>) {
        if matches!(self.flow, Flow::Home | Flow::Exited) {
            return;
        }
        let before = self.boundary();
        let paused = self.seat_pending();
        let pipe = industry::Request::pending(&self.session);
        self.session.tick();
        if before.generation == self.session.generation {
            self.industry.refresh(&self.session, pipe);
        }
        if self.flow == Flow::Stopping {
            self.finish_stop();
            return;
        }
        self.update_flow();
        self.advance(before, paused, elapsed, controls);
        self.refresh_inspection();
        let [yaw, pitch] = self.rotation;
        self.refresh_utility(crate::input::View { yaw, pitch });
        self.crafting.refresh(&self.session);
    }

    fn advance(
        &mut self,
        before: Boundary,
        paused: bool,
        elapsed: f32,
        controls: Option<(Scope, PlayerInput)>,
    ) {
        let after = self.boundary();
        if before != after {
            self.reset_world();
        }
        self.refresh_inventory();
        self.collect_events();
        let pending = self.seat_pending();
        if before != after || paused || pending || after.phase != WorldPhase::Playing {
            if paused != pending {
                self.release_controls();
            }
            self.movement.sync(&self.session);
            return;
        }
        let mut input = match controls {
            Some((scope, input)) if scope == self.scope => input,
            _ => {
                self.attack = false;
                self.pickup = false;
                PlayerInput {
                    yaw: self.rotation[0],
                    pitch: self.rotation[1],
                    ..Default::default()
                }
            }
        };
        if !elapsed.is_finite() || elapsed < 0.0 || !input.valid() {
            self.release_controls();
            self.session.status = "无效的帧输入".into();
            self.movement.sync(&self.session);
            return;
        }
        self.rotation = [input.yaw, input.pitch];
        self.attack |= input.attack;
        self.pickup |= input.pickup;
        self.movement.advance(&mut self.session, elapsed, || {
            input.attack = std::mem::take(&mut self.attack);
            input.pickup = std::mem::take(&mut self.pickup);
            input
        });
    }

    fn collect_events(&mut self) {
        let events = self.session.take_frontier_events();
        if events.vehicle.is_some() {
            self.events.vehicle = events.vehicle;
        }
        if events.resident.is_some() {
            self.events.resident = events.resident;
        }
        if events.page.is_some() {
            self.events.page = events.page;
        }
    }

    pub fn take_frontier_events(&mut self) -> FrontierEvents {
        std::mem::take(&mut self.events)
    }

    // These Session methods report synchronous failures through the same field as snapshots.
    // Preserve the published value, even if the next attempt produces identical text.
    fn try_action<T>(&mut self, send: impl FnOnce(&mut Session) -> T) -> Result<T, CommandError> {
        let previous = std::mem::take(&mut self.session.model.container_error);
        let value = send(&mut self.session);
        let error = std::mem::replace(&mut self.session.model.container_error, previous);
        if error.is_empty() {
            Ok(value)
        } else {
            Err(CommandError::NotSent(error))
        }
    }

    /// Indicates handoff to Session. Later frames publish authoritative outcomes.
    pub fn dispatch(&mut self, scope: Scope, command: Command) -> Result<(), CommandError> {
        use CommandError::*;
        if self.scope != scope {
            return Err(Stale);
        }
        if self.flow != Flow::World || !self.session.connected() || self.seat_pending() {
            return Err(Unavailable);
        }
        self.cancel_preview();
        self.session.flush_container_close().map_err(NotSent)?;
        match command {
            Command::NewCharacter => {
                return self
                    .session
                    .new_character()
                    .then_some(())
                    .ok_or(Unavailable)
            }
            _ if self.session.model.dead() => return Err(Unavailable),
            Command::Inventory(action) => return self.submit_inventory(action),
            Command::Craft(action) => return self.submit_craft(action),
            Command::Chat(text) => self.session.chat(text),
            Command::SelectSlot(slot) => return self.select_slot(slot),
            Command::EditBlock { yaw, pitch, place } => {
                if self.session.pipe_mode()
                    || !self.industry.selection_ready(&self.session)
                    || self.session.model.hp <= 0
                {
                    return Err(Unavailable);
                }
                if !(PlayerInput {
                    yaw,
                    pitch,
                    ..Default::default()
                })
                .valid()
                {
                    return Err(InvalidRotation);
                }
                let sent = self.try_action(|s| s.edit_block(yaw, pitch, place));
                self.crafting.refresh(&self.session);
                return sent;
            }
            Command::Vehicle(..) if self.events.vehicle.is_some() => return Err(UnreadReply),
            Command::Resident(..) if self.events.resident.is_some() => return Err(UnreadReply),
            Command::Page(..) if self.events.page.is_some() => return Err(UnreadReply),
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
        Ok(())
    }
}
