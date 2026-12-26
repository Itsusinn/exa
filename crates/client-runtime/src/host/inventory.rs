//! Borrow for this frame. Retain drawn Action and Drag values without selecting slots again on submission.
use super::{CommandError, Host, Scope};
use crate::input::{self, Panel, View};
use exa_client_session::session::Session;
use exa_protocol::{
    BodyPart, ContainerCommand, ContainerSnapshot, InventoryCommand, InventoryEntry, NeedsAction,
    NeedsView,
};
use std::time::{Duration, Instant};

mod body;
mod preview;
mod slots;
#[cfg(test)]
mod tests;
pub use body::{Body, Gather, Portion, Target};
pub use preview::Preview;
pub use slots::{Click, Drag, Slot, Stack};

type Position = [i32; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chest {
    Waiting(Position),
    Open(Position),
}

/// A preview and an interactive chest share one ordered server subscription.
#[derive(Default)]
enum Access {
    #[default]
    Closed,
    Preview(preview::Watch),
    Waiting {
        position: Position,
        since: Instant,
        tick: Option<u64>,
    },
    Open(Position),
}

impl Access {
    fn chest(&self) -> Option<Chest> {
        match *self {
            Self::Waiting { position, .. } => Some(Chest::Waiting(position)),
            Self::Open(position) => Some(Chest::Open(position)),
            Self::Closed | Self::Preview(_) => None,
        }
    }

    // Wait for a new authoritative publication even when reopening at the same position. Measure timeouts independently of simulation and window deltas.
    fn update(&mut self, position: Option<Position>, tick: Option<u64>, now: Instant) -> bool {
        match *self {
            Self::Waiting {
                position: p,
                since,
                tick: opened_at,
            } => {
                if now.duration_since(since) > Duration::from_secs(3) {
                    return false;
                }
                if position == Some(p) && tick > opened_at {
                    *self = Self::Open(p);
                }
                true
            }
            Self::Open(p) => position == Some(p),
            Self::Closed | Self::Preview(_) => true,
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    access: Access,
    held: Option<Drag>,
    cursor: Option<Slot>,
    part: usize,
    edit: u64,
}

impl State {
    pub(super) fn clear(&mut self) {
        self.held = None;
        self.cursor = None;
        self.part = 0;
        self.edit = self.edit.wrapping_add(1);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    scope: Scope,
    generation: u64,
    player: u32,
    life: u32,
    revision: u64,
    container: Option<(Position, u64)>,
    edit: u64,
}

#[derive(Clone, Debug, PartialEq)]
enum Operation {
    Select(Option<Box<Drag>>),
    Focus(Slot),
    Part(BodyPart),
    Move(Box<Drag>, Option<Slot>),
    Needs(NeedsAction),
    Open(View, Position),
    Close,
}

/// Only Inventory can issue these. Replacing the outer scope cannot refresh the inner ticket.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    stamp: Stamp,
    operation: Operation,
}

impl Action {
    pub(crate) fn world_request(&self) -> bool {
        matches!(self.operation, Operation::Needs(_) | Operation::Open(..))
    }
}

/// The industrial panel retains the device and revision from the hit.
#[derive(Clone, Debug, PartialEq)]
pub enum Shortcut {
    Submit(Action),
    Inspect { id: u64, revision: u64 },
    Unavailable,
}

pub struct Inventory<'a> {
    session: &'a Session,
    state: &'a State,
    view: View,
    scope: Scope,
}

impl<'a> Inventory<'a> {
    pub fn scope(&self) -> Scope {
        self.scope
    }

    pub fn chest(&self) -> Option<Chest> {
        self.state.access.chest()
    }

    pub fn container(&self) -> Option<&'a ContainerSnapshot> {
        let Chest::Open(p) = self.chest()? else {
            return None;
        };
        self.session
            .model
            .container
            .as_ref()
            .filter(|c| c.position == p)
    }

    pub fn container_name(&self) -> Option<&'a str> {
        let p = self.container()?.position;
        let m = &self.session.model;
        Some(
            m.item_registry
                .as_ref()
                .and_then(|r| r.block_item_id(m.terrain.get(p)))
                .map_or("容器", |id| crate::item_name(m, id)),
        )
    }

    pub fn error(&self) -> &'a str {
        &self.session.model.container_error
    }

    pub fn close(&self) -> Option<Action> {
        self.chest().map(|_| self.action(Operation::Close))
    }

    fn stamp(&self) -> Stamp {
        let model = &self.session.model;
        Stamp {
            scope: self.scope,
            generation: self.session.generation,
            player: model.player_id,
            life: model.survival.as_ref().map_or(0, |s| s.life.generation),
            revision: model.inventory.revision,
            container: self.container().map(|c| (c.position, c.revision)),
            edit: self.state.edit,
        }
    }

    fn action(&self, operation: Operation) -> Action {
        Action {
            stamp: self.stamp(),
            operation,
        }
    }

    pub(crate) fn shortcut(&self, panel: Panel, key: input::Command<'_>) -> Option<Shortcut> {
        use input::Command::*;
        let slots = matches!(panel, Panel::Chest | Panel::Inventory);
        let action = match key {
            Interact => match self.target() {
                Some(Target::Equipment { id, revision }) => {
                    return Some(Shortcut::Inspect { id, revision })
                }
                Some(Target::Container(p)) => Some(self.action(Operation::Open(self.view, p))),
                None => None,
            },
            Gather => self.gather(),
            ClaimProvisions => self.claim(),
            ToggleRest => self.rest(),
            UseSlot(i) => self.use_stack(i),
            Treat => self.treat(),
            Navigate(d) if panel == Panel::Body => Some(self.navigate_part(d)),
            Navigate(d) if slots => Some(self.navigate(d)),
            FocusHotbar if slots => {
                Some(self.action(Operation::Focus(Slot::Player(self.selected()))))
            }
            ActivateSlot { secondary, quick } if slots => self.cursor().and_then(|slot| {
                self.click(
                    slot,
                    if quick {
                        Click::Quick
                    } else if secondary {
                        Click::Right
                    } else {
                        Click::Left
                    },
                )
            }),
            ClearSelection if slots => Some(self.clear_selection()),
            Close(Panel::Chest | Panel::RequestingChest) => self.close(),
            _ => return None,
        };
        Some(action.map_or(Shortcut::Unavailable, Shortcut::Submit))
    }
}

impl Host {
    /// Use the camera orientation at event time even before the next simulation step.
    pub fn inventory(&self, view: View) -> Option<Inventory<'_>> {
        (self.accepts_commands() && !self.session.model.dead()).then(|| self.items(view))
    }

    fn items(&self, view: View) -> Inventory<'_> {
        Inventory {
            session: &self.session,
            state: &self.inventory,
            view,
            scope: self.scope,
        }
    }

    pub(crate) fn close_container(&mut self) {
        if self.inventory.access.chest().is_some() {
            self.inventory.access = Access::Closed;
            self.inventory.clear();
            self.session.container(ContainerCommand::Close);
        }
    }

    pub(super) fn refresh_inventory(&mut self) {
        let model = &self.session.model;
        if self.inventory.access.chest().is_some()
            && (self.session.container_denied()
                || !self.inventory.access.update(
                    model.container.as_ref().map(|c| c.position),
                    model.online().and_then(|s| s.tick()),
                    Instant::now(),
                ))
        {
            self.close_container();
        }
        if self
            .inventory
            .held
            .as_ref()
            .is_some_and(|d| !self.items(View::default()).matches_drag(d))
        {
            self.inventory.held = None;
        }
    }

    pub(super) fn submit_inventory(&mut self, action: Action) -> Result<(), CommandError> {
        use CommandError::{NotSent, Stale};
        let items = self.items(View::default());
        if action.stamp != items.stamp() {
            return Err(Stale);
        }
        match action.operation {
            Operation::Focus(slot) => self.inventory.cursor = Some(slot),
            Operation::Part(part) => self.inventory.part = part as usize,
            Operation::Select(drag) => {
                if drag.as_ref().is_some_and(|d| !items.matches_drag(d)) {
                    return Err(Stale);
                }
                self.inventory.held = drag.map(|d| *d);
            }
            Operation::Move(drag, target) => {
                match items.movement(&drag, target)? {
                    slots::Move::Player(c) => self.session.send_inventory(c)?,
                    slots::Move::Chest(c) => self.session.send_container(c).map_err(NotSent)?,
                }
                self.inventory.held = None;
            }
            Operation::Needs(request) => {
                if !items.current(&request) {
                    return Err(Stale);
                }
                self.session.send_needs(request)?;
            }
            Operation::Open(view, position) => {
                if !matches!(self.inventory.access, Access::Closed)
                    || self.items(view).target() != Some(Target::Container(position))
                {
                    return Err(Stale);
                }
                self.session
                    .send_container(ContainerCommand::Open { position })
                    .map_err(NotSent)?;
                self.inventory.access = Access::Waiting {
                    position,
                    since: Instant::now(),
                    tick: self.session.model.online().and_then(|s| s.tick()),
                };
                self.inventory.clear();
            }
            Operation::Close => self.close_container(),
        }
        self.inventory.edit = self.inventory.edit.wrapping_add(1);
        if let Some(held) = &mut self.inventory.held {
            held.stamp.edit = self.inventory.edit;
        }
        Ok(())
    }
}
