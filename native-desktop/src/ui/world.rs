//! 世界界面与菜单共用上下文和绘制器。这里只分配输入和布局，不推进模拟。
use super::Status;
use crate::controls::Controls;
use exa_desktop::Pointer;
use exa_native_client::{
    controller::Ui,
    input::{Capture, Panel},
    Controller, Flow, Frame, Scope,
};
use exa_native_ui::{
    hud::{Hud, Open},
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

#[derive(Default)]
pub(super) struct World {
    hud: Hud,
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
            // 失焦保留普通背包和身体页，身份或座位变化时仍须关闭。
            let keep = !invalid && !self.focused && matches!(panel, Panel::Inventory | Panel::Body);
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
        // 开页的斜线由 Hud 预填，先前按键、拖动和预编辑不带入聊天框。
        self.input.reset(&self.context);
        self.world.page(ui);
        Some(ui)
    }

    pub(super) fn layout(
        &mut self,
        game: &mut Controller,
        size: [u32; 2],
        dpi: f64,
    ) -> (Output, Option<Request>) {
        if self.menu.visible() {
            return (self.run(&game.frame(), size, dpi), None);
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
        self.world_pass(game, &game.frame(), raw, extra)
    }
}

impl Controls {
    /// 在事件前、焦点改变和 tick 后调用。set_ui 可更新作用域，随后重新取帧。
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

    /// 与成功呈现的帧一同移交。丢帧时直接丢弃请求，不能在下一帧换身份重建。
    pub fn dispatch_world(&mut self, request: Request, pointer: &impl Pointer) {
        let effects = request.dispatch(&mut self.ui, &mut self.game);
        self.apply(effects, pointer);
        self.sync_ui(pointer);
    }
}
