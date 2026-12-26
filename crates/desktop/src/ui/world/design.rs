//! J handles desktop input, presentation and file tasks. Solve and build retain the original click action.
use super::{Controls, Panel, Pointer, Request, Scope, Status, Ui};
use exa_client_runtime::{
    audio::Cue,
    controller::{Effects, Intent},
    input::{Command, Focus},
    settings::Paths,
    CommandError, Controller,
};
use exa_desktop::Shutdown;
use exa_ui::{
    design::{self, Designer, Error, FileReply, Operation},
    egui, Output,
};

mod files;
#[cfg(test)]
mod tests;

#[derive(Default)]
enum Pass {
    #[default]
    Idle,
    Drawing,
    FileStarted,
}

#[derive(Default)]
pub(in crate::ui) struct Page {
    ui: Designer,
    files: files::Files,
    opening: bool,
    leaving: Option<(Scope, Panel)>,
    cycle: Option<Intent<'static>>,
    layout: u64,
    pass: Pass,
    pub editing: bool,
}

pub(crate) struct Action {
    layout: u64,
    scope: Scope,
    next: Option<Ui>,
    request: Option<design::Request>,
}

impl Controls {
    pub fn open_design(&mut self, intent: &Intent<'_>, pointer: &impl Pointer) {
        self.sync_ui(pointer);
        if self.ui.consumes() {
            return;
        }
        let effects = match self.game.open_design(intent) {
            Ok(effects) => effects,
            Err(CommandError::Stale) => return,
            Err(_) => {
                self.ui.warn(
                    "The distillation designer is unavailable",
                    "暂时无法打开蒸馏设计器，请稍后重试。".into(),
                );
                return;
            }
        };
        self.apply(effects, pointer);
        let ui = Ui {
            panel: Panel::Design,
            focus: Focus::Control,
            ..Ui::default()
        };
        self.ui.input.reset(&self.ui.context);
        self.ui.world.page(ui);
        self.ui.world.design.opening = true;
        let effects = self.game.set_ui(ui);
        self.apply(effects, pointer);
        self.sync_ui(pointer);
    }
}

impl Page {
    pub fn reset(&mut self) {
        self.ui.reset();
        self.clear_frame();
        self.editing = false;
        // Keep the file slot occupied. Designer invalidated delivery so late imports cannot affect a new page.
    }

    fn clear_frame(&mut self) {
        self.opening = false;
        self.leaving = None;
        self.cycle = None;
        self.pass = Pass::Idle;
    }

    pub(super) fn discard_unpresented(&mut self) {
        if !matches!(self.pass, Pass::Idle) {
            // Invalidate unpresented hits, navigation and actions. Preserve numeric edits and delivery of accepted tasks.
            self.ui.discard_unpresented();
            self.clear_frame();
        }
    }

    pub fn intent(&mut self, intent: &Intent<'_>) {
        self.discard_unpresented();
        if self.leaving.is_some() || intent.inventory.is_some() {
            return;
        }
        let handled = self.ui.intent(intent);
        let next = match intent.command {
            Command::Close(Panel::Design) => Panel::None,
            Command::Open(Panel::Inventory) => Panel::Inventory,
            Command::Cycle { backwards } if !handled && self.cycle.is_none() => {
                // Before controls exist, retain only the navigation scope and view. Never cache activation.
                self.cycle = Some(Intent {
                    scope: intent.scope,
                    view: intent.view,
                    command: Command::Cycle { backwards },
                    inventory: None,
                });
                return;
            }
            _ => return,
        };
        self.leaving = Some((intent.scope, next));
    }

    pub fn begin<'a>(
        &'a mut self,
        game: &'a Controller,
        paths: &Paths,
        raw: &mut egui::RawInput,
        sound: bool,
    ) -> design::Pass<'a> {
        self.discard_unpresented();
        self.layout = self.layout.wrapping_add(1);
        self.pass = Pass::Drawing;
        if self.leaving.is_some() {
            raw.events.clear();
        }
        self.ui.begin(game, paths, raw, sound)
    }

    pub fn collect(
        &mut self,
        result: design::Output,
        output: &mut Output,
        sound: bool,
    ) -> Option<Request> {
        output.consumed |= result.consumed;
        // Controller keeps Control focus. Only desktop text services follow numeric fields because set_ui changes scope.
        self.editing = output.full.platform_output.ime.is_some();
        let opening = std::mem::take(&mut self.opening);
        let leave = self.leaving.take().filter(|(s, _)| *s == result.scope);
        let next = result.ui.or_else(|| {
            leave.map(|(_, panel)| Ui {
                panel,
                ..Ui::default()
            })
        });
        output.cue = result.cue.or_else(|| {
            (sound && result.error.is_none() && (opening || leave.is_some())).then_some(Cue::Click)
        });
        if let Some(cycle) = self.cycle.take().filter(|_| next.is_none()) {
            self.ui.intent(&cycle);
        }
        if next.is_none() && result.request.is_none() {
            return None;
        }
        Some(Request::Design(Box::new(Action {
            layout: self.layout,
            scope: result.scope,
            next,
            request: result.request,
        })))
    }

    fn reply(&mut self, saving: bool, reply: FileReply, game: &mut Controller, paths: &Paths) {
        // File errors appear on the original page. After navigation or edits, log save failure once without a new prompt.
        let diagnostic = reply.error().filter(|_| saving).map(std::io::Error::kind);
        match reply.dispatch(&mut self.ui, game, paths) {
            Err(Error::Command(CommandError::Stale)) => {
                if let Some(error) = diagnostic {
                    eprintln!("Previously confirmed distillation design save failed: {error:?}");
                }
            }
            Err(Error::Command(error)) => eprintln!("Imported design not applied: {error:?}"),
            Ok(()) | Err(Error::File(_)) => {}
        }
    }
}

impl Status {
    /// None means pump returned during shutdown. Keep the original clock and next tick.
    pub(crate) fn design_shutdown(&self, world: Shutdown) -> Option<Shutdown> {
        self.world.design.files.shutdown(world)
    }

    fn designing(&self) -> bool {
        self.focused
            && !self.menu.visible()
            && self.world.ui.panel == Panel::Design
            && !self.world.hud.consumes(None)
    }

    pub(super) fn dispatch_design(
        &mut self,
        game: &mut Controller,
        action: Action,
    ) -> Effects<'static> {
        if !self.designing()
            || game.frame().scope != action.scope
            || !matches!(self.world.design.pass, Pass::Drawing)
            || self.world.design.layout != action.layout
        {
            return Effects::default();
        }
        if let Some(next) = action.next {
            self.input.reset(&self.context);
            self.world.page(next);
            self.blocked = next.panel == Panel::None;
            return game.set_ui(next);
        }
        let Some(request) = action.request else {
            return Effects::default();
        };
        let saving = request.operation() == Operation::Save;
        let page = &mut self.world.design;
        match request.dispatch(&mut page.ui, game, &self.paths) {
            Ok(Some(task)) => {
                if let Some(reply) = page.files.start(task, saving) {
                    page.reply(saving, reply, game, &self.paths);
                } else {
                    page.pass = Pass::FileStarted;
                }
            }
            Ok(None) | Err(Error::Command(CommandError::Stale) | Error::File(_)) => {}
            Err(Error::Command(error)) => eprintln!("Design operation rejected: {error:?}"),
        }
        Effects::default()
    }

    /// Deliver only at the end of finish_ui to avoid interleaving with edits, presses and dispatch in this batch.
    /// After navigation sync_ui collects results independently of drawing during minimize, focus loss or shutdown.
    pub(in crate::ui) fn poll_design(&mut self, game: &mut Controller, presented: bool) {
        // Collect only on the launch frame. Show the accepted action before applying even immediate results.
        let deliver = !self.designing()
            || presented
                && !matches!(self.world.design.pass, Pass::FileStarted)
                && !self.input.has_pending()
                && !self.input.composing()
                && !self.context.input(|i| i.pointer.primary_down());
        let page = &mut self.world.design;
        if presented {
            page.pass = Pass::Idle;
        }
        if let Some((saving, reply)) = page.files.poll(deliver) {
            page.reply(saving, reply, game, &self.paths);
        }
    }
}
