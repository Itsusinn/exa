//! Panels share HUD space and one layout. Keyboard intent and pointer buttons retain their tickets.
use super::{Controls, Status, World};
use exa_client_runtime::{
    controller::{Effects, Intent, Ui},
    input::{Command, Event, Panel},
    Controller, Flow, Frame, Scope,
};
use exa_desktop::Pointer;
use exa_ui::{
    crafting::{self, Crafting},
    egui, frontier,
    hud::{self, Open, View},
    inspection::Supplement,
    inventory, utility, Output,
};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Panels {
    items: inventory::State,
    craft: Crafting,
    queued: Option<Navigation>,
}

enum Navigation {
    // The panel already holds the event-time ticket.
    Delegated,
    // A craft panel can be closed before its first layout creates controls.
    LeaveCraft(Scope, Panel),
}

#[must_use]
pub(crate) enum Request {
    Hud(hud::Request),
    Items(inventory::Request),
    Craft(crafting::Request),
    Frontier(frontier::Request),
    Build(Scope, u64, Box<super::build::Action>),
    Inspection(Box<super::inspection::Action>),
    Design(Box<super::design::Action>),
}

impl Request {
    pub(super) fn dispatch(self, status: &mut Status, game: &mut Controller) -> Effects<'static> {
        let world = &mut status.world;
        match self {
            Self::Hud(r) => r.dispatch(&mut world.hud, game),
            Self::Items(r) => r.dispatch(&mut world.panels.items, game),
            Self::Craft(r) => r.dispatch(&mut world.panels.craft, game),
            Self::Frontier(r) => r.dispatch(&mut world.frontier.ui, game),
            Self::Inspection(action) => status.dispatch_inspection(game, *action),
            Self::Design(action) => status.dispatch_design(game, *action),
            Self::Build(scope, layout, action) => {
                status.dispatch_build(game, scope, layout, *action)
            }
        }
    }
}

fn owns(panel: Panel) -> bool {
    inventory::owns(panel)
        || matches!(
            panel,
            Panel::Craft | Panel::Frontier | Panel::Build | Panel::Inspection | Panel::Design
        )
}

impl World {
    pub(in crate::ui) fn searching_recipes(&self) -> bool {
        self.ui.panel == Panel::Craft && self.panels.craft.editing()
    }

    pub(super) fn panel_active(&self) -> bool {
        owns(self.ui.panel) || self.panels.queued.is_some()
    }

    // set_ui changes scope on navigation. Other changes indicate focus loss, generation change or a session boundary.
    pub(super) fn page(&mut self, ui: Ui) {
        self.panels.reset();
        if self.ui.panel == Panel::Frontier {
            self.frontier.reset();
        }
        if self.ui.panel == Panel::Build {
            self.build.reset();
        }
        if self.ui.panel == Panel::Inspection {
            self.inspection.reset();
        }
        if self.ui.panel == Panel::Design && ui.panel != Panel::Design {
            self.design.reset();
        }
        self.ui = ui;
        self.scope = None;
    }
}

impl Panels {
    pub(super) fn reset(&mut self) {
        self.items.reset();
        self.craft.reset();
        self.queued = None;
    }
}

impl Controls {
    /// Share routing between winit and virtual drivers. Controller handles panel keys and only UI handles the pointer.
    /// Keep synthetic presses out of Controller and always forward releases.
    pub fn translated(
        &mut self,
        event: Event<'_>,
        consumed: bool,
        synthetic: bool,
        pointer: &impl Pointer,
    ) -> bool {
        let ui = &self.ui;
        let panel_key = matches!(event, Event::Key { .. })
            && ui.focused
            && !ui.blocked
            && !ui.menu.visible()
            && !ui.world.hud.consumes(None)
            && ui.world.panels.queued.is_none()
            && !ui.world.searching_recipes()
            && !(matches!(
                ui.world.ui.panel,
                Panel::Build | Panel::Inspection | Panel::Design | Panel::Craft
            ) && ui.input.composing())
            && owns(ui.world.ui.panel);
        self.send(event, synthetic || consumed && !panel_key, pointer) || consumed
    }
}

impl Status {
    pub(crate) fn panel_intent<'a>(&mut self, intent: Intent<'a>) -> Option<Intent<'a>> {
        if !self.focused {
            // Controller::focus closes containers immediately. Never defer Close until focus returns.
            return None;
        }
        let panel = self.world.ui.panel;
        if panel == Panel::Inspection {
            self.world.inspection.intent(&intent);
            return None;
        }
        if panel == Panel::Design {
            self.world.design.intent(&intent);
            return None;
        }
        if panel == Panel::None
            && matches!(intent.command, Command::Open(Panel::Build | Panel::Design))
        {
            return Some(intent);
        }
        if panel == Panel::Build {
            self.world.build.intent(&intent);
            return None;
        }
        if panel == Panel::Frontier {
            self.world.frontier.intent(&intent);
            return None;
        }
        if self.world.searching_recipes() {
            return None;
        }
        let panels = &mut self.world.panels;
        let scope = intent.scope;
        if panel == Panel::Craft {
            let handled = panels.craft.intent(&intent);
            let next = match intent.command {
                Command::Open(Panel::Inventory) => Panel::Inventory,
                Command::Close(Panel::Craft) => Panel::None,
                Command::StartCommand => Panel::Journal,
                _ => return None,
            };
            panels.queued = Some(if handled {
                Navigation::Delegated
            } else {
                Navigation::LeaveCraft(scope, next)
            });
            return None;
        }
        if let Some(other) = panels.items.intent(panel, intent) {
            if other.command == Command::Interact && other.inventory.is_none() {
                return None;
            }
            // Offline roaming has no actionable slots.
            return (!inventory::owns(panel) || other.command == Command::StartCommand)
                .then_some(other);
        }
        // Tab creates intent after releasing capture. Guard this batch with the new scope to prevent click-through.
        self.world.scope = Some(scope);
        panels.queued = Some(Navigation::Delegated);
        None
    }

    pub(super) fn sync_panel(&mut self, game: &Controller) -> Option<Ui> {
        if !self.focused || self.menu.visible() || game.frame().flow != Flow::World {
            return None;
        }
        let panel = self.world.ui.panel;
        let ui = inventory::sync(game, panel).or_else(|| {
            (panel == Panel::Inspection && game.inspection_target().is_none()
                || panel == Panel::Design && game.design().is_none())
            .then(Ui::default)
        })?;
        self.input.reset(&self.context);
        self.world.page(ui);
        self.blocked = ui.panel == Panel::None;
        Some(ui)
    }

    #[cfg(test)]
    pub(super) fn world_pass(
        &mut self,
        game: &Controller,
        frame: &Frame<'_>,
        raw: egui::RawInput,
        extra: Option<Supplement<utility::Action>>,
    ) -> (Output, Option<Request>) {
        self.world_pass_with_background(game, frame, raw, extra, None, |_| {})
    }

    pub(super) fn world_pass_with_background(
        &mut self,
        game: &Controller,
        frame: &Frame<'_>,
        mut raw: egui::RawInput,
        extra: Option<Supplement<utility::Action>>,
        preview: Option<hud::Utility>,
        background: impl FnMut(&egui::Context),
    ) -> (Output, Option<Request>) {
        let panel = self.world.ui.panel;
        let sound = self.file.values.ui_sound;
        let panels = &mut self.world.panels;
        let queued = panels.queued.take();
        let available = !self.world.hud.consumes(None);
        let mut items = (available
            && (inventory::owns(panel) || queued.is_some() && panel == Panel::None))
            .then(|| panels.items.begin(game, panel, &mut raw, sound));
        let mut craft = (available && panel == Panel::Craft).then(|| {
            panels.craft.begin_with_tutorial(
                game,
                &mut raw,
                sound,
                self.file.values.survival_tutorial_complete,
            )
        });
        let mut frontier = (available && panel == Panel::Frontier)
            .then(|| self.world.frontier.ui.begin(frame, &mut raw, sound));
        let mut build = (available && panel == Panel::Build)
            .then(|| self.world.build.begin(game, &mut raw, sound));
        let mut design = (available && panel == Panel::Design)
            .then(|| self.world.design.begin(game, &self.paths, &mut raw, sound));
        let mut inspection = (available && panel == Panel::Inspection)
            .then(|| self.world.inspection.begin(game, &mut raw, sound, extra));
        let panel = items.as_ref().map_or(panel, inventory::Pass::panel);
        let mut view = View::new(game, panel, &self.file.values);
        view.utility = preview;
        view.weather = self.world.weather;
        super::frontier::hint(frame, &mut view);
        super::build::hint(
            &mut self.world.hints,
            game,
            &mut view,
            std::time::Duration::from_secs_f64(raw.time.unwrap_or_default()),
        );
        let mut hud = self.world.hud.begin(&self.context, frame, &mut raw, view);
        let mut output =
            self.menu
                .run_with_background(&self.context, raw, frame, background, |ui| {
                    if let Some(body) = hud.show(ui) {
                        if let Some(page) = &mut items {
                            page.show(ui, body, &hud);
                        } else if let Some(page) = &mut craft {
                            page.show(ui, body);
                        } else if let Some(page) = &mut frontier {
                            page.show(ui, body);
                        } else if let Some(page) = &mut build {
                            page.show(ui, body);
                        } else if let Some(page) = &mut inspection {
                            page.show(ui, body);
                        } else if let Some(page) = &mut design {
                            page.show(ui, body);
                        }
                    }
                });
        let hud = hud.finish(&self.context);
        let items = items.map(inventory::Pass::finish);
        let craft = craft.map(|page| page.finish(&self.context));
        let frontier = frontier.map(|page| page.finish(&self.context));
        let build = build.map(|page| page.finish(&self.context));
        let inspection = inspection.map(|page| page.finish(&self.context));
        let design = design.map(|page| page.finish(&self.context));
        let accept = !output.consumed && !hud.consumed;
        let mut request = hud.request.map(Request::Hud);
        output.ui = hud.ui;
        output.cue = hud.cue;
        output.consumed |= hud.consumed;
        let mut journal = None;
        if let Some(result) = design {
            if accept && self.focused && result.scope == frame.scope {
                if result
                    .error
                    .as_ref()
                    .is_some_and(|e| *e != exa_client_runtime::CommandError::Stale)
                {
                    self.warn(
                        "Design request not accepted",
                        "设计操作未受理，请核对参数和计算状态。".into(),
                    );
                }
                request = self.world.design.collect(result, &mut output, sound);
            } else {
                self.world.design.discard_unpresented();
            }
        } else if let Some(result) = inspection {
            if accept && self.focused && result.scope == frame.scope {
                request = self.world.inspection.collect(
                    result,
                    &mut output,
                    game,
                    self.world.ui.focus,
                    sound,
                );
            } else {
                self.world.inspection.reset();
            }
        } else if let Some(result) = build {
            if accept && self.focused && result.scope == frame.scope {
                if result.error.is_some() {
                    self.warn(
                        "Construction requirements changed",
                        "建造条件已变化，请重新核对。".into(),
                    );
                }
                request = self.world.build.collect(result, &mut output, sound);
            } else {
                self.world.build.reset();
            }
        } else if let Some(result) = items.filter(|r| accept && r.scope == frame.scope) {
            output.consumed |= result.consumed;
            output.cue = result.cue.or(output.cue);
            request = request.or(result.request.map(Request::Items));
            match result.ui.map(|ui| ui.panel) {
                Some(Panel::Journal) => journal = Some((result.scope, Open::Journal)),
                Some(Panel::Craft) => output.ui = Some(Crafting::ui()),
                _ => output.ui = output.ui.or(result.ui),
            }
            if result.error.is_some() {
                self.warn(
                    "Requested inventory action is unavailable",
                    "当前无法执行此操作，请重新选择。".into(),
                );
            }
        } else if let Some(mut result) = craft.filter(|r| accept && r.scope == frame.scope) {
            let early = match queued {
                Some(Navigation::LeaveCraft(scope, next)) if scope == result.scope => Some(next),
                _ => None,
            };
            if result.error.is_some() {
                self.warn(
                    "Craft action is stale",
                    "制作操作已失效，请重新核对。".into(),
                );
            } else if let Some(next) = early {
                if next == Panel::Journal {
                    result.slash = Some(result.scope);
                } else {
                    result.ui = Some(Ui {
                        panel: next,
                        ..Default::default()
                    });
                    result.cue = sound.then_some(exa_client_runtime::audio::Cue::Click);
                }
            }
            output.consumed |= result.consumed;
            output.cue = result.cue.or(output.cue);
            output.ui = output.ui.or(result.ui);
            request = request.or(result.request.map(Request::Craft));
            journal = result.slash.map(|scope| (scope, Open::Slash));
        } else if let Some(result) = frontier.filter(|r| accept && r.scope == frame.scope) {
            output.consumed |= result.consumed;
            output.ui = result.ui;
            if result.error.is_some() {
                self.warn(
                    "Vehicle or community action is stale",
                    "车辆或居民操作已失效，请重新核对。".into(),
                );
            } else {
                output.cue = result.cue.or(self.world.frontier.opening_cue(sound));
                request = result.request.map(Request::Frontier);
            }
        }
        if let Some((scope, how)) = journal {
            output.ui = self.world.hud.open(frame, scope, how);
            // The HUD plays the sound when first drawing the entry.
            output.cue = None;
        }
        if let Some(ui) = output.ui {
            self.input.reset(&self.context);
            self.world.page(ui);
        }
        if self.focused {
            self.blocked = output.consumed && !self.modal();
        }
        (output, request)
    }
}
