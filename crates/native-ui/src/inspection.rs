//! Begin E inspection once per frame, draw each pass and consume one frozen action after finish.
use crate::theme;
use egui::{Context, RawInput, Rect, Ui};
use exa_native_client::{
    audio::Cue,
    controller::{self, Intent},
    input::{self, Focus, Panel},
    inspection::{self as model, Action, Assembly, Feedback, Instruments, Port, Target},
    CommandError, Controller, Scope,
};
use exa_protocol::{Equipment, EquipmentKind as Kind, HeatControlMode as Mode, ThermalSettings};

mod controls;
mod diagram;
mod layout;
mod readings;
mod report;
#[cfg(test)]
mod tests;

use controls::{Button, Controls, Drawing};

/// Borrow utility_panel briefly and retain target, text and frozen actions before borrowing inspection.
/// T must distinguish different revisions even when position or label matches.
pub struct Supplement<T> {
    pub target: Target,
    pub rows: Vec<Row<T>>,
}

pub enum Row<T> {
    Note(String),
    Warning(String),
    Button { label: String, action: Option<T> },
}

pub struct Inspection<T = ()> {
    target: Option<Target>,
    serial: u64,
    controls: Controls<T>,
    details: bool,
    closing: Option<Scope>,
    notice: Option<&'static str>,
    number: Option<String>,
    draft: Option<model::Draft>,
    editor_epoch: u64,
    editing: bool,
    presented: Option<Presented<T>>,
}

struct Presented<T> {
    navigation: Controls<T>,
    details: bool,
    notice: Option<&'static str>,
    number: Option<String>,
    editing: bool,
}

impl<T> Default for Inspection<T> {
    fn default() -> Self {
        Self {
            target: None,
            serial: 0,
            controls: Controls::default(),
            details: false,
            closing: None,
            notice: None,
            number: None,
            draft: None,
            editor_epoch: 0,
            editing: false,
            presented: None,
        }
    }
}

#[must_use]
pub struct Output<T = ()> {
    pub scope: Scope,
    pub ui: Option<controller::Ui>,
    pub cue: Option<Cue>,
    pub consumed: bool,
    pub error: Option<CommandError>,
    pub request: Option<Request<T>>,
}

pub enum Operation<T> {
    Process(Action),
    Extra(T),
}

#[must_use]
pub struct Request<T = ()> {
    serial: u64,
    target: Target,
    operation: Operation<T>,
}

impl<T> Request<T> {
    pub fn operation(&self) -> &Operation<T> {
        &self.operation
    }

    /// Submit before syncing focus. Extensions receive Controller only on button activation.
    pub fn dispatch_with(
        self,
        page: &mut Inspection<T>,
        game: &mut Controller,
        extra: impl FnOnce(&mut Controller, T) -> Result<(), CommandError>,
    ) -> Result<(), CommandError> {
        if page.serial != self.serial
            || page.target != Some(self.target)
            || game.inspection_target() != Some(self.target)
        {
            return Err(CommandError::Stale);
        }
        let result = match self.operation {
            Operation::Process(action) => game.apply_inspection(action),
            Operation::Extra(action) => extra(game, action),
        };
        if result.is_err() {
            page.notice = Some("操作未提交，请重新核对目标、修订和设置。");
        } else if page.number.is_some() {
            page.number = None;
            page.editor_epoch = page.serial;
        }
        result
    }
}

impl Request<()> {
    pub fn dispatch(
        self,
        page: &mut Inspection,
        game: &mut Controller,
    ) -> Result<(), CommandError> {
        self.dispatch_with(page, game, |_, ()| Err(CommandError::Unavailable))
    }
}

struct View<'a> {
    name: &'a str,
    device: &'a Equipment,
    supported: bool,
    meters: Instruments<'a>,
    ports: Vec<Port>,
    feedback: &'a Feedback,
    assembly: Assembly<'a>,
    error: &'a str,
}

impl<'a> From<&model::Inspection<'a>> for View<'a> {
    fn from(p: &model::Inspection<'a>) -> Self {
        Self {
            name: p.name,
            device: p.device,
            supported: p.supporting_pipe,
            meters: p.instruments(),
            ports: p.ports().collect(),
            feedback: p.feedback,
            assembly: p.assembly,
            error: p.error,
        }
    }
}

#[must_use]
pub struct Pass<'a, T = ()> {
    page: &'a mut Inspection<T>,
    scope: Scope,
    panel: Option<model::Inspection<'a>>,
    extra: Option<Supplement<T>>,
    sound: bool,
    v5: bool,
    drawn: Option<Drawing<T>>,
}

fn ui(focus: Focus) -> controller::Ui {
    controller::Ui {
        panel: Panel::Inspection,
        focus,
        ..Default::default()
    }
}

impl<T: Clone + PartialEq> Inspection<T> {
    /// Record the displayed page after request and focus handoff even on idle frames.
    pub fn presented(&mut self) {
        self.presented = self.target.map(|_| Presented {
            navigation: self.controls.navigation(),
            details: self.details,
            notice: self.notice,
            number: self.number.clone(),
            editing: self.editing,
        });
    }

    /// Call before the next intent or begin. Return whether restoration succeeded. Exit text editing on failure.
    pub fn discard_unpresented(&mut self) -> bool {
        self.serial = self.serial.wrapping_add(1);
        self.editor_epoch = self.serial;
        self.closing = None;
        let Some(saved) = &self.presented else {
            self.controls = Controls::default();
            self.number = None;
            self.editing = false;
            self.details = false;
            return false;
        };
        let mut navigation = saved.navigation.navigation();
        // Inventory and loss confirmations can change independently of device revision. Match old navigation buttons exactly.
        navigation
            .hits
            .retain(|(key, _)| self.controls.hits.iter().any(|(current, _)| current == key));
        self.controls = navigation;
        self.details = saved.details;
        self.notice = saved.notice;
        self.number.clone_from(&saved.number);
        self.editing = saved.editing;
        true
    }

    pub fn reset(&mut self) {
        let serial = self.serial.wrapping_add(1);
        *self = Self::default();
        self.serial = serial;
        self.editor_epoch = serial;
    }

    /// Sync nonempty Ui only after dispatch. Switching text focus changes scope.
    pub fn set_ui(
        &mut self,
        game: &mut Controller,
        next: controller::Ui,
    ) -> controller::Effects<'static> {
        let previous = game.inspection_target();
        let effects = game.set_ui(next);
        if next.panel == Panel::Inspection && self.target == previous {
            self.presented = None;
            self.target = game.inspection_target();
            self.controls.rebind();
        } else {
            self.reset();
        }
        effects
    }

    pub fn intent(&mut self, intent: &Intent<'_>) -> bool {
        use input::Command as Key;
        if intent.inventory.is_some() {
            return false;
        }
        if intent.command == Key::Close(Panel::Inspection) {
            self.closing = Some(intent.scope);
            return true;
        }
        if self.target.map(|t| t.scope) != Some(intent.scope) {
            return false;
        }
        match intent.command {
            Key::Cycle { backwards } => self.controls.cycle(backwards),
            Key::Activate if self.editing => self.controls.cycle(false),
            Key::Activate => self.controls.activate(),
            Key::Page { backwards } => self.controls.page(backwards),
            _ => return false,
        }
        true
    }

    pub fn begin<'a>(
        &'a mut self,
        game: &'a Controller,
        raw: &mut RawInput,
        sound: bool,
        v5: bool,
    ) -> Pass<'a, T> {
        self.begin_with(game, raw, sound, v5, None)
    }

    pub fn begin_with<'a>(
        &'a mut self,
        game: &'a Controller,
        raw: &mut RawInput,
        sound: bool,
        v5: bool,
        extra: Option<Supplement<T>>,
    ) -> Pass<'a, T> {
        let scope = game.frame().scope;
        let panel = game
            .inspection()
            .filter(|p| raw.focused && p.target().scope == scope);
        self.prepare(raw, panel.as_ref().map(model::Inspection::target));
        let current = panel.as_ref().and_then(|p| p.draft);
        if current != self.draft.as_ref() {
            self.presented = None;
            self.number = None;
            self.editor_epoch = self.serial;
            self.draft = current.cloned();
            self.controls.invalidate();
            raw.events.clear();
        }
        Pass {
            extra: extra.filter(|s| Some(s.target) == self.target),
            page: self,
            scope,
            panel,
            sound,
            v5,
            drawn: None,
        }
    }

    fn prepare(&mut self, raw: &mut RawInput, target: Option<Target>) {
        self.serial = self.serial.wrapping_add(1);
        if target != self.target || target.is_none() {
            self.presented = None;
            if matches!((self.target, target), (Some(a), Some(b)) if a.scope == b.scope && a.id == b.id)
            {
                self.controls.invalidate();
                self.number = None;
                self.editor_epoch = self.serial;
            } else {
                let closing = self.closing;
                self.reset();
                self.closing = closing;
            }
            self.target = target;
            raw.events.clear();
            raw.events.push(egui::Event::PointerGone);
        }
        self.controls.prepare(raw, self.editing);
    }
}

impl<T: Clone + PartialEq> Pass<'_, T> {
    pub fn show(&mut self, ui: &mut Ui, area: Rect) {
        let Some(panel) = &self.panel else { return };
        let view = View::from(panel);
        let rect = area.intersect(ui.clip_rect());
        if !rect.is_positive() {
            self.drawn = None;
            return;
        }
        self.drawn = Some(Drawing::layout(ui, rect, self, &view, self.drawn.as_ref()));
    }

    pub fn finish(self, ctx: &Context) -> Output<T> {
        let page = self.page;
        let mut out = Output {
            scope: self.scope,
            ui: None,
            cue: None,
            consumed: true,
            error: None,
            request: None,
        };
        let Some(target) = page.target else {
            page.reset();
            out.ui = Some(controller::Ui::default());
            out.error = Some(CommandError::Unavailable);
            return out;
        };
        let choice = if page.closing.take() == Some(self.scope) {
            Some(Button::Close)
        } else if let Some(draw) = self.drawn {
            page.number = draw.number.clone();
            let choice = page.controls.finish(draw);
            let editing = page.controls.focus == Some(Button::Number);
            if page.editing != editing {
                page.editing = editing;
                out.ui = Some(ui(if editing { Focus::Text } else { Focus::Control }));
                ctx.request_repaint();
            }
            choice
        } else {
            page.controls = Controls::default();
            return out;
        };
        let Some(choice) = choice else { return out };
        page.notice = None;
        let operation = match choice {
            Button::Close => {
                // The desktop closes via set_ui only after confirmed presentation.
                out.ui = Some(controller::Ui::default());
                None
            }
            Button::Details => {
                page.details = !page.details;
                page.controls.reveal = true;
                None
            }
            Button::Number => return out,
            Button::Process(_, action) => Some(Operation::Process(action)),
            Button::Extra(action) => Some(Operation::Extra(action)),
        };
        out.request = operation.map(|operation| Request {
            serial: page.serial,
            target,
            operation,
        });
        out.cue = self.sound.then_some(Cue::Click);
        ctx.request_repaint();
        out
    }
}
