//! Inventory, container and body share input ownership. Call begin, show and finish each frame.
//! Consume Output only after Menu::run_with returns, then synchronize the desktop panel.
use egui::{Event, PointerButton, RawInput};
use exa_client_runtime::{
    audio::Cue,
    controller::{Effects, Intent, Ui},
    input::{Command as Key, Panel},
    inventory::{Action, Chest, Drag, Inventory, Shortcut, Slot},
    Command, CommandError, Controller, Flow, Frame, Scope,
};
use exa_protocol::BodyPart;

mod body;
mod grid;
mod layout;
#[cfg(test)]
mod tests;
mod transfer;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Page(Panel),
    Filter(grid::Filter),
    Cell(Slot),
    Part(BodyPart),
    Treat,
    Rest,
    Claim,
    Use(u8),
    Clear,
    Transfer,
    Browse(Slot),
}

enum Choice {
    Page(Panel),
    Filter(grid::Filter),
    Preview(Slot),
    Submit(Action),
    Unavailable,
}

struct Press {
    control: Control,
    button: PointerButton,
    choice: Option<Choice>,
    drag: Option<Drag>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    scope: Scope,
    revision: u64,
    chest: Option<Chest>,
    storage: Option<u64>,
}

impl Stamp {
    fn read(game: &Controller) -> Option<Self> {
        let f = game.frame();
        let items = game.inventory();
        (f.flow == Flow::World && f.world.ready && (f.demo || items.is_some())).then(|| Self {
            scope: f.scope,
            revision: f.world.inventory.revision,
            chest: items.as_ref().and_then(Inventory::chest),
            storage: items
                .as_ref()
                .and_then(Inventory::container)
                .map(|c| c.revision),
        })
    }

    fn page(self, panel: Panel) -> Panel {
        match self.chest {
            Some(Chest::Waiting(_)) => Panel::RequestingChest,
            Some(Chest::Open(_)) if self.storage.is_some() => Panel::Chest,
            _ if matches!(panel, Panel::RequestingChest | Panel::Chest) => Panel::None,
            _ => panel,
        }
    }
}

#[derive(Default)]
pub struct State {
    stamp: Option<Stamp>,
    panel: Panel,
    epoch: u64,
    press: Option<Press>,
    filter: grid::Filter,
    focus: Option<Control>,
    page_slot: Option<Slot>,
    board: Option<egui::Rect>,
    keyboard: bool,
    transfer: Option<transfer::Pending>,
    notice: Option<&'static str>,
    pending: Option<(Scope, Panel, Choice)>,
    #[cfg(test)]
    hits: Vec<(Control, egui::Rect)>,
}

#[must_use]
pub struct Request {
    stamp: Stamp,
    epoch: u64,
    action: Action,
}

impl Request {
    pub fn action(&self) -> &Action {
        &self.action
    }

    /// Consume the original button ticket once. Acceptance by Controller still requires authoritative confirmation.
    pub fn dispatch(self, state: &mut State, game: &mut Controller) -> Effects<'static> {
        if state.epoch != self.epoch || Stamp::read(game) != Some(self.stamp) {
            return Effects {
                dispatch: Some(Err(CommandError::Stale)),
                ..Default::default()
            };
        }
        let transfer = self
            .action
            .transfer()
            .and_then(|drag| transfer::Pending::new(game, drag));
        let out = game.dispatch(self.stamp.scope, Command::Inventory(self.action));
        if matches!(out.dispatch, Some(Ok(())))
            && (transfer.is_some() || game.inventory().is_some_and(|v| v.held().is_some()))
        {
            state.transfer = transfer;
        }
        state.notice = match &out.dispatch {
            Some(Ok(())) => None,
            Some(Err(CommandError::Stale)) => Some("物品或行动已变化，请重新选择。"),
            _ => Some("暂时无法执行，请检查当前状态。"),
        };
        out
    }
}

#[must_use]
pub struct Output {
    pub scope: Scope,
    pub ui: Option<Ui>,
    pub request: Option<Request>,
    pub cue: Option<Cue>,
    pub error: Option<CommandError>,
    pub consumed: bool,
}

#[must_use]
pub struct Pass<'a> {
    state: &'a mut State,
    frame: Frame<'a>,
    bindings: exa_client_runtime::input::Bindings,
    items: Option<Inventory<'a>>,
    active: bool,
    shown: bool,
    sound: bool,
    choice: Option<Choice>,
    out: Output,
}

pub fn owns(panel: Panel) -> bool {
    matches!(
        panel,
        Panel::Inventory | Panel::Body | Panel::Tasks | Panel::Chest | Panel::RequestingChest
    )
}

fn page(panel: Panel) -> Ui {
    Ui {
        panel,
        ..Default::default()
    }
}

/// Sync the host panel after ticks and container requests before dispatching another event.
pub fn sync(game: &Controller, panel: Panel) -> Option<Ui> {
    let next = reconcile(Stamp::read(game), panel);
    (next != panel).then(|| page(next))
}

fn reconcile(stamp: Option<Stamp>, panel: Panel) -> Panel {
    match stamp {
        Some(s) => s.page(panel),
        None if owns(panel) => Panel::None,
        None => panel,
    }
}

impl State {
    /// Deliver only unhandled Controller intents. Return inspection and slash chat unchanged.
    /// Process at most one command per batch so later keys cannot reach the opening page.
    pub fn intent<'i>(&mut self, panel: Panel, intent: Intent<'i>) -> Option<Intent<'i>> {
        let scope = intent.scope;
        let choice = match intent.command {
            Key::Open(Panel::Inventory) => Choice::Page(Panel::Inventory),
            Key::Open(p @ (Panel::Body | Panel::Tasks | Panel::Craft))
                if matches!(panel, Panel::Inventory | Panel::Body | Panel::Tasks) =>
            {
                Choice::Page(p)
            }
            Key::Close(p) if p == panel && owns(p) && intent.inventory.is_none() => {
                Choice::Page(Panel::None)
            }
            _ if owns(panel) || panel == Panel::None => match intent.inventory {
                Some(Shortcut::Submit(action)) => Choice::Submit(action),
                Some(Shortcut::Unavailable) => Choice::Unavailable,
                _ => return Some(intent),
            },
            _ => return Some(intent),
        };
        self.pending.get_or_insert((scope, panel, choice));
        None
    }

    /// Call immediately on every blur even if focus returns within the frame.
    pub fn reset(&mut self) {
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            ..Default::default()
        };
    }

    /// Pass the host page in panel. Follow Controller for container publication, timeout and closure.
    pub fn begin<'a>(
        &'a mut self,
        game: &'a Controller,
        panel: Panel,
        raw: &mut RawInput,
        ui_sound: bool,
    ) -> Pass<'a> {
        let frame = game.frame();
        let stamp = Stamp::read(game);
        let pending = self.pending.take();
        let current = reconcile(stamp, panel);
        let revised = self.stamp != stamp;
        let changed =
            self.panel != current || self.stamp.map(|s| s.scope) != stamp.map(|s| s.scope);
        if changed || !raw.focused || stamp.is_none() {
            self.reset();
        } else if revised {
            self.press = None;
        }
        self.stamp = stamp;
        self.panel = current;
        let active = raw.focused && stamp.is_some();
        let consumed = owns(panel) || owns(current) || pending.is_some();
        let mut out = Output {
            scope: frame.scope,
            ui: (current != panel).then(|| page(current)),
            request: None,
            cue: None,
            error: None,
            consumed,
        };
        let mut choice = None;
        if let Some((scope, origin, command)) = pending {
            if active && scope == frame.scope && panel == origin && current == panel {
                choice = Some(command);
            } else {
                out.error = Some(CommandError::Stale);
            }
        }
        if consumed {
            if choice.is_some() {
                self.keyboard = true;
            } else if raw
                .events
                .iter()
                .any(|e| matches!(e, Event::PointerMoved(_) | Event::PointerButton { .. }))
            {
                self.keyboard = false;
            }
            raw.events.retain(|event| {
                !matches!(event, Event::Key { .. } | Event::Text(_) | Event::Ime(_))
            });
            if !active
                || changed
                || revised
                || choice.is_some()
                || raw.events.contains(&Event::PointerGone)
            {
                self.press = None;
                raw.events
                    .retain(|e| !matches!(e, Event::PointerButton { pressed: true, .. }));
            }
        }
        Pass {
            state: self,
            frame,
            items: game.inventory(),
            bindings: game.bindings(),
            active,
            shown: false,
            sound: ui_sound,
            choice,
            out,
        }
    }
}

impl Pass<'_> {
    pub fn panel(&self) -> Panel {
        self.state.panel
    }

    pub fn finish(mut self) -> Output {
        if !self.shown {
            self.state.press = None;
        }
        let (Some(stamp), Some(choice)) = (self.state.stamp, self.choice) else {
            return self.out;
        };
        self.state.press = None;
        self.state.notice = None;
        match choice {
            Choice::Page(p) => self.out.ui = Some(page(p)),
            Choice::Filter(filter) => self.state.filter = filter,
            Choice::Preview(slot) => self.state.page_slot = Some(slot),
            Choice::Submit(action) => {
                self.out.request = Some(Request {
                    stamp,
                    epoch: self.state.epoch,
                    action,
                });
            }
            Choice::Unavailable => {
                self.out.error = Some(CommandError::Unavailable);
                self.state.notice = Some("当前无法执行这项操作。");
                return self.out;
            }
        }
        // The HUD supplies hints while the journal is open.
        if self.sound
            && self
                .out
                .ui
                .as_ref()
                .is_none_or(|u| u.panel != Panel::Journal)
        {
            self.out.cue = Some(Cue::Click);
        }
        self.out
    }
}
