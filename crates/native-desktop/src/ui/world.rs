//! World UI and menus share context and painter. Route input and layout here without advancing simulation.
use super::Status;
use crate::controls::Controls;
use exa_desktop::Pointer;
use exa_native_client::{
    controller::Ui,
    input::{Capture, Panel},
    Controller, Flow, Frame, Scope,
};
use exa_native_ui::{
    hud::{Hud, Open, Utility},
    Output,
};
use winit::event::WindowEvent;

mod build;
mod design;
mod frontier;
mod inspection;
mod panels;
pub(crate) use panels::Request;

#[cfg(test)]
mod tests;

#[test]
fn scene_text_stays_out_of_hud_and_pause_layouts() {
    use crate::ui::tests::Driver;
    use exa_native_ui::world_text::Mesh;

    let mut d = Driver::new(&["--demo"]);
    let mut mesh = Mesh::default();
    for pause in [false, true] {
        let c = &mut d.controls;
        if pause {
            let _ = c.game.set_ui(c.ui.menu.pause().unwrap());
        }
        let mut passes = 0;
        let (mut out, request) =
            c.ui.layout_with_background(&mut c.game, [1280, 800], 1., |ctx| {
                passes += 1;
                crate::labels::tests::sample(ctx, &mut mesh);
                if passes == 1 {
                    ctx.request_discard("Shared instrument and UI relayout");
                }
            });
        assert_eq!(passes, 2);
        assert_eq!(out.full.platform_output.num_completed_passes, 2);
        assert_eq!(tests::label(&out, "左击画面控制视角").is_some(), !pause);
        assert_eq!(tests::label(&out, "继续漫游").is_some(), pause);
        assert!(tests::label(&out, "101.33").is_none());
        assert!(request.is_none() && out.action.is_none());
        out.full.textures_delta.clear();
        d.finish(out);
    }
}

#[derive(Default)]
pub(super) struct World {
    pub(super) hud: Hud,
    pub(super) weather: Option<exa_native_client::weather::Weather>,
    panels: panels::Panels,
    frontier: frontier::Page,
    inspection: inspection::Page,
    pub(super) build: build::Page,
    pub(super) design: design::Page,
    hints: build::Prompts,
    pub(super) ui: Ui,
    scope: Option<Scope>,
    owner: Option<(u64, Option<u64>, u32, u32)>,
}

impl Status {
    fn sync_world(&mut self, frame: &Frame<'_>) -> Option<Ui> {
        self.sync(frame);
        let mut close = self.world.hud.sync(&self.context, frame, self.focused);
        let scope = (frame.flow == Flow::World && !self.menu.visible()).then_some(frame.scope);
        let panel = self.world.ui.panel;
        let owner = scope.map(|_| {
            (
                frame.generation,
                frame.frontier_source,
                frame.world.player_id,
                frame
                    .world
                    .survival
                    .as_ref()
                    .map_or(0, |s| s.life.generation),
            )
        });
        let invalid = owner.is_none()
            || owner != self.world.owner
            || frame.world.dead()
            || frame.seat_pending && panel != Panel::Frontier
            || !frame.connected && !frame.demo;
        self.world.owner = owner;
        let changed = self.world.scope.is_some() && self.world.scope != scope;
        let changed = if panel == Panel::Frontier {
            self.world.frontier.invalidated(frame.seat_pending, changed)
        } else {
            changed
        };
        if self.world.panel_active() && (invalid || changed || !self.focused) {
            self.world.panels.reset();
            self.world.frontier.reset();
            self.world.build.reset();
            self.world.inspection.reset();
            self.world.design.reset();
            // Keep inventory and body pages on focus loss but close them on identity or seat changes.
            let keep = !invalid
                && !self.focused
                && matches!(panel, Panel::Inventory | Panel::Body | Panel::Tasks);
            if scope.is_some() && panel != Panel::None && !keep {
                close = Some(Ui::default());
            }
        }
        if self.world.scope != scope || close.is_some() {
            self.input.reset(&self.context);
            self.world.scope = scope;
        }
        if close.is_some() || scope.is_none() {
            self.world.ui = Ui::default();
        }
        close
    }

    pub(super) fn modal(&self) -> bool {
        self.world.panel_active() || self.world.hud.consumes(None)
    }

    pub(super) fn hit(&self, event: &WindowEvent, capture: Capture) -> bool {
        capture == Capture::Free
            && matches!(
                event,
                WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. }
            )
            && self.world.hud.consumes(self.input.pointer())
    }

    fn open(&mut self, frame: &Frame<'_>, scope: Scope, how: Open) -> Option<Ui> {
        if self.menu.visible() || self.blocked {
            return None;
        }
        let ui = self.world.hud.open(frame, scope, how)?;
        // Hud prefills the opening slash. Keep previous keys, drags and preedit out of chat.
        self.input.reset(&self.context);
        self.world.page(ui);
        Some(ui)
    }

    #[cfg(test)]
    pub(crate) fn layout(
        &mut self,
        game: &mut Controller,
        size: [u32; 2],
        dpi: f64,
    ) -> (Output, Option<Request>) {
        self.layout_with_background(game, size, dpi, |_| {})
    }

    pub(super) fn layout_with_background(
        &mut self,
        game: &mut Controller,
        size: [u32; 2],
        dpi: f64,
        background: impl FnMut(&exa_native_ui::egui::Context),
    ) -> (Output, Option<Request>) {
        #[cfg(feature = "mcp")]
        if let Some(mut layout) = self.automation.take() {
            layout.begin(self, game, size, dpi);
            let result = self.compose(game, size, dpi, background);
            layout.record(&result.0);
            self.automation = Some(layout);
            return result;
        }
        self.compose(game, size, dpi, background)
    }

    fn compose(
        &mut self,
        game: &mut Controller,
        size: [u32; 2],
        dpi: f64,
        background: impl FnMut(&exa_native_ui::egui::Context),
    ) -> (Output, Option<Request>) {
        if self.menu.visible() {
            return (
                self.run_with_background(&game.frame(), size, dpi, background),
                None,
            );
        }
        let mut raw = self.raw(size, dpi);
        let extra = if self.world.ui.panel == Panel::Inspection
            && self.focused
            && !self.world.hud.consumes(None)
        {
            self.world.inspection.supplement(game, &mut raw)
        } else {
            None
        };
        let preview = Utility::read(
            game,
            self.world.ui.panel,
            self.focused && !self.world.hud.consumes(None),
        );
        self.world_pass_with_background(game, &game.frame(), raw, extra, preview, background)
    }
}

impl Controls {
    /// Call before events, on focus changes and after ticks. Refresh the frame after set_ui may change scope.
    pub fn sync_ui(&mut self, pointer: &impl Pointer) {
        while let Some(ui) = self
            .ui
            .sync_world(&self.game.frame())
            .or_else(|| self.ui.sync_panel(&self.game))
        {
            let effects = self.game.set_ui(ui);
            self.apply(effects, pointer);
        }
        self.ui.poll_design(&mut self.game, false);
    }

    pub fn journal(&mut self, scope: Scope, how: Open, pointer: &impl Pointer) {
        self.sync_ui(pointer);
        if let Some(ui) = self.ui.open(&self.game.frame(), scope, how) {
            let effects = self.game.set_ui(ui);
            self.apply(effects, pointer);
            self.sync_ui(pointer);
        }
    }

    /// Hand off with the presented frame. Drop requests on skipped frames to avoid rebuilding under another identity.
    pub fn dispatch_world(&mut self, request: Request, pointer: &impl Pointer) {
        let effects = request.dispatch(&mut self.ui, &mut self.game);
        self.apply(effects, pointer);
        self.sync_ui(pointer);
    }
}
