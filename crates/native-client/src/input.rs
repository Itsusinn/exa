//! Shared window and replay input arbitration. After entry, refocus or panel closure, the first click
//! takes control and a second click mines. Virtual mode changes local state only.
//!
//! Call [Input::sync] immediately on session, focus or UI changes, including transient
//! seat waits within a frame. Consume [Input::event] results in order, execute commands and
//! sync actual panels before dispatching the next event. Failed B/J/E opens leave world control available.
//! Aim with [Input::view] and displayed items and revisions at event time. Session handles hits and submission.
//!
//! Call [Input::take_frame] once per display frame. Map matching fields to PlayerInput
//! and pass the current scope to Host::tick. The host latches F/G until the first 30 Hz step, catches up
//! and checks stage, generation and seat waits around polling. On every [Output::release_controls]
//! call Host::release_controls immediately and refresh scope before the next event. Preserve all focus events.

use std::collections::{HashMap, HashSet};

mod bindings;
#[path = "input/shortcuts.rs"]
mod shortcuts;
pub use bindings::{Binding, Bindings, ACTIONS};
pub use shortcuts::*;
#[cfg(test)]
#[path = "input/tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Native,
    Virtual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Press,
    Repeat,
    Release,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    Left,
    Right,
}

/// Use modifier snapshots for UI shortcuts. Track left and right physical keys separately for elevation and sprint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event<'a> {
    Key {
        physical: Key,
        logical: Key,
        edge: Edge,
        modifiers: Modifiers,
    },
    /// Forward committed text only. Suppress text from consumed shortcuts such as slash opening chat.
    Text(&'a str),
    Button(Button, Edge),
    /// Raw relative motion, positive right and down, independent of UI scaling.
    Motion {
        dx: f64,
        dy: f64,
    },
    /// Vertical scroll lines, positive upward.
    Wheel(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub yaw: f32,
    pub pitch: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: -0.10,
        }
    }
}

impl View {
    fn angles(yaw: f64, pitch: f64) -> Self {
        let yaw = yaw.rem_euclid(std::f64::consts::TAU) as f32;
        Self {
            yaw: if yaw >= std::f32::consts::TAU {
                0.0
            } else {
                yaw
            },
            pitch: pitch.clamp(-1.45, 1.45) as f32,
        }
    }
}

/// Provide only when ready. Apply spawn view and hotbar slot on source change, new life or respawn.
/// Ordinary snapshots, corrections and seat changes preserve immediate local turns.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct World {
    pub generation: u64,
    pub life_generation: u32,
    pub dead: bool,
    pub seat_pending: bool,
    pub demo: bool,
    pub spawn: View,
    pub selected_slot: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Context {
    pub focused: bool,
    pub world: Option<World>,
    pub panel: Panel,
    pub focus: Focus,
    pub route_active: bool,
    pub item_selected: bool,
    pub craft_available: bool,
    pub body_available: bool,
    pub frontier_available: bool,
}

impl Context {
    fn playable(self) -> bool {
        self.world.is_some_and(|w| !w.dead && !w.seat_pending)
    }

    fn can_capture(self) -> bool {
        self.focused && self.playable() && self.panel == Panel::None && self.focus == Focus::None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameInput {
    pub forward: f32,
    pub strafe: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub jump: bool,
    pub descend: bool,
    pub sprint: bool,
    pub attack: bool,
    pub pickup: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capture {
    Free,
    Pending(u64),
    Captured,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Request(u64),
    /// Release or cancel only this request so stale callbacks cannot free a newer session's pointer.
    Release(u64),
}

#[must_use = "host must handle pointer requests, pipe cancellation and input commands"]
#[derive(Debug, Default, PartialEq)]
pub struct Output<'a> {
    pub cursor: Option<Cursor>,
    /// Even virtual mode must discard F/G edges already handed off but still awaiting a fixed step.
    pub release_controls: bool,
    pub cancel_route: bool,
    pub command: Option<Command<'a>>,
}

pub struct Input {
    mode: Mode,
    context: Context,
    capture: Capture,
    ticket: u64,
    view: View,
    sensitivity: f64,
    bindings: Bindings,
    slot: u8,
    wheel: f64,
    // Track physical keys and movement permission at press time. UI transitions cannot turn earlier presses into movement.
    keys: HashMap<Key, bool>,
    buttons: HashSet<Button>,
    attack: bool,
    pickup: bool,
}

impl Input {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            context: Context::default(),
            capture: Capture::Free,
            ticket: 0,
            view: View::default(),
            sensitivity: 1.0,
            bindings: Bindings::default(),
            slot: 0,
            wheel: 0.0,
            keys: HashMap::new(),
            buttons: HashSet::new(),
            attack: false,
            pickup: false,
        }
    }

    pub fn bindings(&self) -> Bindings {
        self.bindings
    }

    pub fn set_bindings(&mut self, bindings: Bindings) {
        if self.bindings != bindings {
            self.keys.clear();
            self.attack = false;
            self.pickup = false;
            self.bindings = bindings;
        }
    }

    pub fn set_sensitivity(&mut self, value: f64) {
        if value.is_finite() {
            self.sensitivity = value.clamp(0.5, 2.0);
        }
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn capture(&self) -> Capture {
        self.capture
    }

    pub(crate) fn shift_held(&self) -> bool {
        [Key::ShiftLeft, Key::ShiftRight]
            .iter()
            .any(|key| self.keys.get(key) == Some(&true))
    }

    /// Call on explicit release, capture loss or window close. Focus restoration never captures automatically.
    pub fn release(&mut self) -> Output<'static> {
        self.keys.clear();
        self.buttons.clear();
        self.attack = false;
        self.pickup = false;
        self.wheel = 0.0;
        let release_controls = self.capture != Capture::Free;
        let owned = self.mode == Mode::Native && release_controls;
        self.capture = Capture::Free;
        Output {
            cursor: owned.then_some(Cursor::Release(self.ticket)),
            release_controls,
            ..Output::default()
        }
    }

    pub fn sync(&mut self, next: Context) -> Output<'static> {
        let old = std::mem::replace(&mut self.context, next);
        let identity = |c: Context| c.world.map(|w| (w.generation, w.life_generation, w.dead));
        let changed = identity(old) != identity(next);
        let blur = old.focused && !next.focused;
        let mut out = Output::default();
        if changed {
            let world = next.world.unwrap_or_default();
            let View { yaw, pitch } = world.spawn;
            self.view = if yaw.is_finite() && pitch.is_finite() {
                View::angles(yaw.into(), pitch.into())
            } else {
                View::default()
            };
            self.slot = world.selected_slot.min(8);
        }
        if changed || blur || (!next.can_capture() && self.capture != Capture::Free) {
            out = self.release();
        }
        let opened = old.panel != next.panel && next.panel != Panel::None;
        out.cancel_route = old.route_active
            && (blur || changed || (opened && next.route_active) || !next.playable());
        if blur && next.panel == old.panel && old.panel.close_on_blur() {
            out.command = Some(Command::Close(old.panel));
        }
        out
    }

    /// Report by request ID. Keep the pointer free on failure and revoke stale successful captures.
    pub fn capture_result(&mut self, ticket: u64, success: bool) -> Output<'static> {
        let mut out = Output::default();
        if self.mode == Mode::Native {
            if self.capture == Capture::Pending(ticket) {
                self.capture = if success {
                    Capture::Captured
                } else {
                    Capture::Free
                };
            } else if success && !(ticket == self.ticket && self.capture == Capture::Captured) {
                out.cursor = Some(Cursor::Release(ticket));
            }
        }
        out
    }

    /// Forward releases even when consumed by the UI. Never replay synthetic restoration presses.
    pub fn event<'a>(&mut self, event: Event<'a>, consumed: bool) -> Output<'a> {
        let mut out = Output::default();
        match event {
            Event::Key {
                physical,
                edge: Edge::Release,
                ..
            } => {
                self.keys.remove(&physical);
            }
            Event::Button(button, Edge::Release) => {
                self.buttons.remove(&button);
            }
            _ if consumed || !self.context.focused => {}
            Event::Key {
                physical,
                logical,
                edge: Edge::Press,
                modifiers,
            } => {
                if !self.keys.contains_key(&physical) {
                    out = self.key(physical, logical, modifiers);
                    let moving = self.capture == Capture::Captured
                        && !modifiers.alt
                        && !modifiers.meta
                        && out.command.is_none()
                        && !out.cancel_route;
                    self.keys.insert(physical, moving);
                }
            }
            Event::Text(text) if self.context.accepts_text() && !text.is_empty() => {
                out.command = Some(Command::Text(text));
            }
            Event::Button(button, Edge::Press) if self.buttons.insert(button) => {
                if self.capture == Capture::Captured {
                    out.command = match (self.context.route_active, button) {
                        (true, Button::Left) => None,
                        (true, Button::Right) => Some(Command::PipePoint),
                        (false, Button::Left) => Some(Command::Mine),
                        (false, Button::Right) => Some(Command::Place),
                    };
                } else if self.capture == Capture::Free
                    && self.context.can_capture()
                    && button == Button::Left
                {
                    match self.mode {
                        Mode::Virtual => self.capture = Capture::Captured,
                        Mode::Native => {
                            self.ticket = self.ticket.wrapping_add(1);
                            self.capture = Capture::Pending(self.ticket);
                            out.cursor = Some(Cursor::Request(self.ticket));
                        }
                    }
                }
            }
            Event::Motion { dx, dy }
                if self.capture == Capture::Captured && dx.is_finite() && dy.is_finite() =>
            {
                let rate = 0.0025 * self.sensitivity;
                self.view = View::angles(
                    self.view.yaw as f64 + dx * rate,
                    self.view.pitch as f64 - dy * rate,
                );
            }
            Event::Wheel(lines) if self.capture == Capture::Captured && lines.is_finite() => {
                let total = self.wheel + lines;
                self.wheel = total.fract();
                if total.abs() >= 1.0 {
                    let slot = (self.slot as i32 - (total.trunc() % 9.0) as i32).rem_euclid(9);
                    out = self.select(slot as u8);
                }
            }
            _ => {}
        }
        out
    }

    pub(crate) fn set_slot(&mut self, slot: u8) {
        self.slot = slot;
    }

    fn select(&mut self, slot: u8) -> Output<'static> {
        self.slot = slot;
        Output {
            command: Some(Command::SelectSlot(slot)),
            cancel_route: self.context.route_active,
            ..Output::default()
        }
    }

    /// Deliver once per displayed frame. Consume F/G edges and retain held keys and orientation.
    /// Send neutral input with UI open and None during loading, death or pending seat changes.
    pub fn take_frame(&mut self) -> Option<FrameInput> {
        if !self.context.playable() {
            return None;
        }
        let mut step = FrameInput {
            yaw: self.view.yaw,
            pitch: self.view.pitch,
            ..FrameInput::default()
        };
        if self.capture == Capture::Captured {
            use Direction::*;
            use Key::*;
            let down = |key| self.keys.get(&self.bindings.key(key)) == Some(&true);
            let held = |a, b| down(a) || down(b);
            let axis =
                |positive: bool, negative: bool| (i8::from(positive) - i8::from(negative)) as f32;
            step.forward = axis(held(W, Arrow(Up)), held(S, Arrow(Down)));
            step.strafe = axis(held(D, Arrow(Right)), held(A, Arrow(Left)));
            step.jump = down(Space);
            step.descend = self.shift_held();
            step.sprint = held(CtrlLeft, CtrlRight);
            step.attack = std::mem::take(&mut self.attack);
            step.pickup = std::mem::take(&mut self.pickup);
        }
        Some(step)
    }
}
