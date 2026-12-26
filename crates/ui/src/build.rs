//! B edits construction geometry only. Handle opening and set_ui before reading the new scope.
//! Begin once per frame. Repeat show in the HUD area and dispatch only after finish.
use crate::theme;
use egui::{Context, RawInput, Rect, Ui};
use exa_client_runtime::item_name;
use exa_client_runtime::{
    audio::Cue,
    controller::{self, Intent},
    industry::{self, Build},
    input::{self, Capture, Focus, Panel},
    CommandError, Controller, Scope,
};
use exa_protocol::{ColumnDesign, EquipmentKind as Kind, TankSize};

mod controls;
mod hint;
mod import;
#[cfg(test)]
mod tests;

use controls::{Button, Controls, Drawing};
pub use hint::Hints;
pub use import::{Import, ImportError, Reply};

/// Freeze the device and applied specification on entry. Bind input and asynchronous reads to this boundary.
#[derive(Clone, Debug, PartialEq)]
struct Selection {
    scope: Scope,
    rotation: [f32; 2],
    slot: u8,
    revision: u64,
    kind: Kind,
    target: Option<(u64, u64)>,
    tank: Option<TankSize>,
    column: Option<ColumnDesign>,
}

impl Selection {
    fn from_build(b: &Build<'_>, rotation: [f32; 2]) -> Option<Self> {
        let kind = b.selected?;
        if b.route.active || !(kind.is_column() || b.tank.is_some()) {
            return None;
        }
        Some(Self {
            scope: b.scope(),
            rotation,
            slot: b.slot(),
            revision: b.inventory_revision(),
            kind,
            target: b.target.map(|d| (d.id, d.revision)),
            tank: b.tank,
            column: b.column.cloned(),
        })
    }
}

#[derive(Default)]
pub struct Specs {
    selection: Option<Selection>,
    epoch: u64,
    frame: u64,
    fields: [String; 2],
    controls: Controls,
    pending: Option<Scope>,
    notice: String,
}

#[must_use]
pub struct Output {
    pub scope: Scope,
    pub ui: Option<controller::Ui>,
    pub cue: Option<Cue>,
    pub request: Option<Request>,
    pub import: Option<Import>,
    pub error: Option<CommandError>,
    pub consumed: bool,
}

#[must_use]
pub struct Request {
    frame: u64,
    scope: Scope,
    action: industry::Action,
}

impl Request {
    /// Return Ui only on success. Saving specifications still requires a separate right-click to build.
    pub fn dispatch(
        self,
        page: &mut Specs,
        game: &mut Controller,
    ) -> Result<controller::Ui, CommandError> {
        if page.frame != self.frame || game.frame().scope != self.scope {
            return Err(CommandError::Stale);
        }
        game.apply_build(self.action).inspect_err(|_| {
            page.notice = "建造条件已变化，请重新核对规格。".into();
        })?;
        page.reset();
        Ok(controller::Ui::default())
    }
}

#[must_use]
pub struct Pass<'a> {
    page: &'a mut Specs,
    scope: Scope,
    build: Option<Build<'a>>,
    title: &'a str,
    sound: bool,
    close: bool,
    drawn: Option<Drawing>,
}

impl Specs {
    /// Handle B only in the world and sync the returned Ui before dispatching another event.
    pub fn open(game: &Controller, intent: &Intent<'_>) -> Option<controller::Ui> {
        if intent.inventory.is_some()
            || intent.command != input::Command::Open(Panel::Build)
            || game.capture() != Capture::Captured
            || game.camera()?.view != intent.view
        {
            return None;
        }
        let b = game.industry()?;
        let selected = Selection::from_build(&b, game.frame().rotation)?;
        (selected.scope == intent.scope).then_some(controller::Ui {
            panel: Panel::Build,
            focus: Focus::Control,
            ..Default::default()
        })
    }

    /// Call on blur, exit and disconnect even without a subsequent draw.
    pub fn reset(&mut self) {
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            frame: self.frame.wrapping_add(1),
            ..Default::default()
        };
    }

    /// After presentation record visible buttons and focus even without a request.
    pub fn presented(&mut self) {
        self.controls.presented();
    }

    /// Revoke unpresented layout before the next batch. Clear waits only for new imports never dispatched.
    pub fn discard_unpresented(&mut self, unsubmitted_import: bool) {
        self.frame = self.frame.wrapping_add(1);
        self.controls.discard_unpresented();
        if unsubmitted_import {
            self.pending = None;
        }
    }

    pub fn intent(&mut self, intent: &Intent<'_>) -> bool {
        use input::Command as Key;
        if intent.inventory.is_some()
            || self.selection.as_ref().map(|s| s.scope) != Some(intent.scope)
        {
            return false;
        }
        let c = &mut self.controls;
        match intent.command {
            Key::Cycle { backwards } => c.cycle(backwards),
            Key::Activate => c.activate(),
            Key::Open(Panel::Inventory) => c.leave = Some(Panel::Inventory),
            Key::Close(Panel::Build) => c.leave = Some(Panel::None),
            _ => return false,
        }
        true
    }

    pub fn begin<'a>(
        &'a mut self,
        game: &'a Controller,
        raw: &mut RawInput,
        sound: bool,
    ) -> Pass<'a> {
        let f = game.frame();
        let build = game.industry();
        let selected = build
            .as_ref()
            .and_then(|b| Selection::from_build(b, f.rotation));
        let title = selected
            .as_ref()
            .map_or("", |s| item_name(f.world, s.kind.item_id()));
        let close = !self.prepare(selected, raw);
        Pass {
            page: self,
            scope: f.scope,
            build,
            title,
            sound,
            close,
            drawn: None,
        }
    }

    fn prepare(&mut self, selection: Option<Selection>, raw: &mut RawInput) -> bool {
        self.frame = self.frame.wrapping_add(1);
        if !raw.focused
            || selection.is_none()
            || self.selection.is_some() && self.selection != selection
        {
            self.reset();
            raw.events.clear();
            return false;
        }
        if self.selection.is_none() {
            if let Some(tank) = selection.as_ref().and_then(|s| s.tank) {
                self.fields = [tank.diameter.to_string(), tank.height.to_string()];
            }
            self.selection = selection;
            raw.events.clear();
        }
        self.controls.input(raw);
        true
    }

    fn tank(&self) -> Option<TankSize> {
        let size = TankSize {
            diameter: self.fields[0].parse().ok()?,
            height: self.fields[1].parse().ok()?,
        };
        size.valid().then_some(size)
    }
}

impl Pass<'_> {
    pub fn show(&mut self, ui: &mut Ui, area: Rect) {
        let area = area.intersect(ui.clip_rect());
        if self.close || !area.is_positive() {
            return;
        }
        let mut draw = Drawing::default();
        draw.layout(ui, area, self.page, self.title);
        if let Some(first) = &self.drawn {
            draw.click = first.click;
        }
        self.drawn = Some(draw);
    }

    pub fn finish(self, ctx: &Context) -> Output {
        let mut out = Output {
            scope: self.scope,
            ui: None,
            cue: None,
            request: None,
            import: None,
            error: None,
            consumed: true,
        };
        let page = self.page;
        if self.close {
            out.ui = Some(controller::Ui::default());
            out.error = Some(CommandError::Stale);
            return out;
        }
        let Some(button) = page.controls.finish(self.drawn) else {
            return out;
        };
        ctx.request_repaint();
        out.cue = self.sound.then_some(Cue::Click);
        match button {
            Button::Leave(panel) => {
                // Propose a destination only. The host resets after presenting and accepting navigation.
                out.ui = Some(controller::Ui {
                    panel,
                    ..Default::default()
                });
            }
            Button::Edit(_) => {}
            Button::Step(index, value) => page.fields[index] = value.to_string(),
            Button::Import => out.import = page.start_import(),
            Button::Apply(size) => {
                let action = self.build.as_ref().and_then(|b| {
                    if let Some(size) = size {
                        b.set_tank(size)
                    } else {
                        b.use_column(b.column?.clone())
                    }
                });
                if let Some(action) = action {
                    out.request = Some(Request {
                        scope: self.scope,
                        frame: page.frame,
                        action,
                    });
                } else {
                    out.error = Some(CommandError::Unavailable);
                    out.cue = None;
                }
            }
        }
        out
    }
}
