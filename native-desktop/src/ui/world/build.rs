//! B edits local build specifications. Controller handles rotation, routing, cancellation and placement.
use super::{Controls, Panel, Pointer, Request, Scope, Status, Ui};
use exa_native_client::{
    audio::Cue,
    controller::{Effects, Intent},
    input::Command,
    inventory::Target,
    Controller,
};
use exa_native_ui::{
    build::{self, Hints, Specs},
    egui,
    hud::{Hint, View},
    Output,
};
use std::time::Duration;

mod reader;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(in crate::ui) struct Page {
    specs: Specs,
    opening: bool,
    leaving: Option<(Scope, Panel)>,
    pub editing: bool,
    layout: u64,
    unpresented: bool,
    staged_import: bool,
    reader: reader::Reader,
}

pub(crate) enum Action {
    Apply(build::Request),
    Import(build::Import),
    Leave(Ui),
}

impl Controls {
    pub fn open_build(&mut self, intent: &Intent<'_>, pointer: &impl Pointer) {
        self.sync_ui(pointer);
        if self.ui.consumes() {
            return;
        }
        let Some(ui) = Specs::open(&self.game, intent) else {
            self.ui.warn(
                "Select a tank or column before opening specifications",
                "请先选中储罐或蒸馏塔，再按 B 调整规格。".into(),
            );
            return;
        };
        self.ui.input.reset(&self.ui.context);
        self.ui.world.page(ui);
        self.ui.world.build.opening = true;
        let effects = self.game.set_ui(ui);
        self.apply(effects, pointer);
        self.sync_ui(pointer);
    }
}

impl Page {
    pub fn reset(&mut self) {
        self.specs.reset();
        self.leaving = None;
        self.opening = false;
        self.editing = false;
        self.unpresented = false;
        self.staged_import = false;
        self.layout = self.layout.wrapping_add(1);
        // Keep the read slot occupied across close and reopen until the old task returns.
        self.reader.invalidate();
    }

    fn discard_unpresented(&mut self) {
        if std::mem::take(&mut self.unpresented) {
            self.specs
                .discard_unpresented(std::mem::take(&mut self.staged_import));
        }
    }

    pub fn intent(&mut self, intent: &Intent<'_>) {
        // Clear stale state before new keyboard intent arrives ahead of begin.
        self.discard_unpresented();
        if self.leaving.is_some() || intent.inventory.is_some() {
            return;
        }
        self.specs.intent(intent);
        // Remember the first navigation in this batch even before Specs has a selection.
        let panel = match intent.command {
            Command::Close(Panel::Build) => Panel::None,
            Command::Open(Panel::Inventory) => Panel::Inventory,
            _ => return,
        };
        self.leaving = Some((intent.scope, panel));
    }

    pub fn begin<'a>(
        &'a mut self,
        game: &'a Controller,
        raw: &mut egui::RawInput,
        sound: bool,
    ) -> build::Pass<'a> {
        self.discard_unpresented();
        self.layout = self.layout.wrapping_add(1);
        self.unpresented = true;
        if self.leaving.is_some() {
            raw.events.clear();
        }
        self.specs.begin(game, raw, sound)
    }

    pub fn collect(
        &mut self,
        result: build::Output,
        output: &mut Output,
        sound: bool,
    ) -> Option<Request> {
        output.consumed |= result.consumed;
        // Controller focus changes operation scope. Numeric fields only toggle platform text input.
        self.editing = output.full.platform_output.ime.is_some();
        let opening = std::mem::take(&mut self.opening);
        let leave = self.leaving.take().filter(|(s, _)| *s == result.scope);
        output.cue = result.cue.or_else(|| {
            (sound && (opening || leave.is_some()) && result.error.is_none()).then_some(Cue::Click)
        });
        let action = if let Some(ui) = result.ui {
            Action::Leave(ui)
        } else if let Some((_, panel)) = leave {
            Action::Leave(Ui {
                panel,
                ..Default::default()
            })
        } else if let Some(apply) = result.request {
            Action::Apply(apply)
        } else {
            let import = result.import?;
            self.staged_import = true;
            Action::Import(import)
        };
        Some(Request::Build(result.scope, self.layout, Box::new(action)))
    }
}

impl Status {
    pub(super) fn dispatch_build(
        &mut self,
        game: &mut Controller,
        scope: Scope,
        layout: u64,
        action: Action,
    ) -> Effects<'static> {
        if !self.focused
            || self.menu.visible()
            || self.world.ui.panel != Panel::Build
            || self.world.hud.consumes(None)
            || game.frame().scope != scope
            || !self.world.build.unpresented
            || self.world.build.layout != layout
        {
            return Effects::default();
        }
        let page = &mut self.world.build;
        let ui = match action {
            Action::Apply(request) => match request.dispatch(&mut page.specs, game) {
                Ok(ui) => ui,
                Err(error) => {
                    // Specs displays errors inline and keeps the input. Avoid a second notification.
                    eprintln!("Build specifications not applied: {error:?}");
                    return Effects::default();
                }
            },
            Action::Import(import) => {
                page.staged_import = false;
                page.reader
                    .start(scope, import, &self.paths, &mut page.specs, game);
                return Effects::default();
            }
            Action::Leave(ui) => ui,
        };
        self.input.reset(&self.context);
        self.world.page(ui);
        self.blocked = ui.panel == Panel::None;
        game.set_ui(ui)
    }

    /// Resolve navigation, focus loss and disconnect first. Keep reads out of the interval between button sampling and dispatch.
    pub(in crate::ui) fn poll_build(&mut self, game: &mut Controller) {
        let current = self.focused
            && self.world.ui.panel == Panel::Build
            && !self.menu.visible()
            && !self.world.hud.consumes(None);
        let page = &mut self.world.build;
        if page.staged_import {
            // The host abandoned import. Clear the button's waiting state.
            page.discard_unpresented();
        } else if std::mem::take(&mut page.unpresented) {
            page.specs.presented();
        }
        if let Err(error) = page.reader.poll(current, &mut page.specs, game) {
            self.warn("Could not load the column design", error);
        }
    }
}

#[derive(Default)]
pub(super) struct Prompts {
    hints: Hints,
    combined: String,
}

pub(super) fn hint<'a>(
    prompts: &'a mut Prompts,
    game: &Controller,
    view: &mut View<'a>,
    now: Duration,
) {
    let Some(hint) = prompts.hints.update(game, view.panel, now) else {
        return;
    };
    let f = game.frame();
    if f.seat_pending
        || f.world
            .online()
            .and_then(|o| o.scene())
            .and_then(|s| s.driven_by(f.world.player_id))
            .is_some()
    {
        return;
    }
    // The pipe tool takes right click. Otherwise keep the V prompt. Device prompts include E and blocking reasons.
    let container = matches!(view.target, Some(Target::Container(_)));
    if (view.hint.is_some() || container)
        && !game
            .industry()
            .is_some_and(|b| b.route.active || b.route.pending.is_some())
    {
        if view.hint.is_none() {
            prompts.combined = format!("E 打开容器    {}", hint.text);
            view.hint = Some(Hint {
                text: &prompts.combined,
                invalid: hint.invalid,
            });
        }
        return;
    }
    view.hint = Some(hint);
}
