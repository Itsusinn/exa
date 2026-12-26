//! Observe the V panel after each tick and drain all three channels even when hidden.
//! Call set_ui before drawing panel. Return the original ticket without matching actions by text.
use crate::{controller::Effects, Command, CommandError, Controller, Flow, Frame, Scope};
pub use exa_client::presentation::FrontierTarget as Target;
use exa_client::session::{FrontierEvents, Interaction, PageTurn, VehicleClick};
pub use exa_protocol::frontier::private::Selection;
use exa_protocol::{
    community::{Action as ResidentAction, PanelKey, Scores},
    frontier::private::TrackingPage,
    vehicle::{VehicleAction, VehicleTarget},
};

mod feedback;
mod garage;
#[cfg(test)]
mod tests;
mod view;
pub use view::{hint, tracking_summary};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Home,
    Service,
    Cargo,
    Slot(u8),
    Confirm(VehicleAction),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    Nearby,
    Placement([i32; 3]),
    Aim(Target),
    Garage(VehicleTarget),
    Driving(VehicleTarget),
    Dialogue(PanelKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open(Tab),
    Vehicle(VehicleAction),
    Resident(ResidentAction),
    First(PageTurn),
    Next(PageTurn),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket {
    version: Scope,
    action: Action,
}

#[derive(Debug)]
pub struct Button {
    pub label: String,
    pub ticket: Ticket,
}

impl Button {
    pub fn action(&self) -> Action {
        self.ticket.action
    }
}

pub struct Panel {
    pub subject: Subject,
    pub tab: Tab,
    pub description: String,
    pub actions: Vec<Button>,
    pub scores: Scores,
    pub tracking: TrackingPage,
    pub summary: String,
    pub pages: Vec<Button>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Unsent,
    Waiting(u64),
    Completed(u64, String),
    Rejected(u64, String),
}

#[derive(Debug, Default)]
pub struct Feedback {
    pub vehicle: Status,
    pub resident: Status,
    pub page: Status,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Owner {
    source: u64,
    player_id: u32,
    generation: u32,
    session: u64,
}

fn owner(f: &Frame<'_>) -> Option<Owner> {
    let online = f.world.online()?;
    let view = online.private()?;
    let source = f.frontier_source?;
    (f.flow == Flow::World
        && f.connected
        && !f.demo
        && !f.world.dead()
        && !online.failed()
        && online.source().connection == source
        && f.world.player_id == view.player_id
        && f.world.survival.as_ref()?.life.generation == view.generation)
        .then_some(Owner {
            source,
            player_id: view.player_id,
            generation: view.generation,
            session: f.generation,
        })
}

#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    owner: Owner,
    scope: Scope,
    rotation: [f32; 2],
    // PageTurn uses only its source page and cursor. Vehicle and offer changes do not invalidate it.
    context: Option<(Subject, Tab, u64)>,
}

#[derive(Default)]
struct Group {
    version: Scope,
    stamp: Option<Stamp>,
    actions: Vec<Action>,
}

type Choices = Vec<(String, Action)>;

impl Group {
    fn bind(&mut self, stamp: Stamp, choices: Choices) -> Vec<Button> {
        if self.stamp != Some(stamp)
            || !self.actions.iter().copied().eq(choices.iter().map(|c| c.1))
        {
            self.version = Scope::default();
            self.stamp = Some(stamp);
            self.actions = choices.iter().map(|c| c.1).collect();
        }
        choices
            .into_iter()
            .map(|(label, action)| Button {
                label,
                ticket: Ticket {
                    version: self.version,
                    action,
                },
            })
            .collect()
    }

    fn active(&self) -> bool {
        self.stamp.is_some() && !self.actions.is_empty()
    }
}

#[derive(Default)]
pub struct Frontier {
    owner: Option<Owner>,
    selected: Option<u64>,
    tab: Tab,
    actions: Group,
    pages: Group,
    unread: FrontierEvents,
    feedback: Feedback,
}

impl Frontier {
    /// V and Escape dismiss local actions only. Inspection and dialogue have separate end requests.
    pub fn close(&mut self) {
        self.tab = Tab::Home;
        self.actions.stamp = None;
        self.pages.stamp = None;
    }

    fn sync(&mut self, frame: &Frame<'_>) -> Option<Owner> {
        let current = owner(frame);
        if current != self.owner {
            *self = Self {
                owner: current,
                ..Default::default()
            };
        }
        let current = current?;
        let online = frame.world.online()?;
        let selected = match &online.private()?.selection {
            Some(Selection::Vehicle(c)) => Some(c.target.id),
            _ => None,
        };
        if self
            .actions
            .stamp
            .or(self.pages.stamp)
            .is_some_and(|s| s.scope != frame.scope)
        {
            self.close();
        }
        if self.selected != selected {
            self.actions.stamp = None;
            self.tab = Tab::Home;
            self.selected = selected;
        }
        Some(current)
    }

    /// This model exclusively consumes three Controller receipt channels and keeps their latest HUD state.
    pub fn observe(&mut self, game: &mut Controller) {
        let events = game.take_frontier_events();
        self.update(&game.frame(), events);
    }

    fn update(&mut self, frame: &Frame<'_>, events: FrontierEvents) {
        if self.sync(frame).is_none() {
            return;
        }
        self.feedback.receive(&mut self.unread, events);
        self.feedback.pending(frame);
        // Losing access between draws permanently invalidates previously drawn buttons.
        if self.actions.active() || self.pages.active() {
            let _ = self.panel(frame);
        }
    }

    pub fn feedback(&self) -> &Feedback {
        &self.feedback
    }

    /// Allow one pending action per channel until its outcome reaches the UI or log.
    #[must_use = "consume vehicle, resident and tracking receipts separately even with the panel closed"]
    pub fn take_events(&mut self) -> FrontierEvents {
        std::mem::take(&mut self.unread)
    }

    /// Local page turns skip dispatch. Other actions use Controller Effects and remain pending after enqueue.
    pub fn press(&mut self, game: &mut Controller, ticket: Ticket) -> Effects<'static> {
        let result = self.resolve(&game.frame(), ticket);
        let effects = match result {
            Ok(None) => return Effects::default(),
            Ok(Some((scope, command))) => game.dispatch(scope, command),
            Err(error) => Effects {
                dispatch: Some(Err(error)),
                ..Default::default()
            },
        };
        if matches!(&effects.dispatch, Some(Err(e)) if *e != CommandError::Stale) {
            let status = match ticket.action {
                Action::Open(_) | Action::Vehicle(_) => &mut self.feedback.vehicle,
                Action::Resident(_) => &mut self.feedback.resident,
                Action::First(_) | Action::Next(_) => &mut self.feedback.page,
            };
            if !matches!(status, Status::Waiting(_)) {
                *status = Status::Unsent;
            }
        }
        self.feedback.pending(&game.frame());
        effects
    }

    fn group(&mut self, action: Action) -> &mut Group {
        match action {
            Action::First(_) | Action::Next(_) => &mut self.pages,
            _ => &mut self.actions,
        }
    }

    fn resolve(
        &mut self,
        frame: &Frame<'_>,
        ticket: Ticket,
    ) -> Result<Option<(Scope, Command)>, CommandError> {
        // Take the original scope and orientation first. Closed or spent buttons cannot reactivate frame projections.
        let displayed = self.group(ticket.action);
        if displayed.version != ticket.version || !displayed.actions.contains(&ticket.action) {
            return Err(CommandError::Stale);
        }
        let stamp = displayed.stamp.ok_or(CommandError::Stale)?;
        // Reproject only to verify revisions. Submit the original ticket even when labels match.
        self.panel(frame).ok_or(CommandError::Stale)?;
        let current = self.group(ticket.action);
        if current.version != ticket.version {
            return Err(CommandError::Stale);
        }
        current.stamp = None;
        let Owner {
            source,
            player_id,
            generation,
            ..
        } = stamp.owner;
        let command = match ticket.action {
            Action::Open(tab) => {
                self.tab = tab;
                return Ok(None);
            }
            Action::Vehicle(action) => {
                if matches!(self.tab, Tab::Confirm(_)) {
                    self.tab = Tab::Service;
                }
                Command::Vehicle(
                    source,
                    VehicleClick {
                        player_id,
                        generation,
                        rotation: stamp.rotation,
                        action,
                    },
                )
            }
            Action::Resident(action) => {
                let [yaw, pitch] = stamp.rotation;
                Command::Resident(
                    source,
                    Interaction {
                        player_id,
                        generation,
                        yaw,
                        pitch,
                        action,
                    },
                )
            }
            Action::First(turn) | Action::Next(turn) => Command::Page(source, turn),
        };
        Ok(Some((stamp.scope, command)))
    }
}
