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
    egui,
    hud::{Hud, Open, Request, View},
    Output,
};
use winit::event::WindowEvent;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct World {
    hud: Hud,
    pub(super) ui: Ui,
    scope: Option<Scope>,
}

impl Status {
    fn sync_world(&mut self, frame: &Frame<'_>) -> Option<Ui> {
        self.sync(frame);
        let close = self.world.hud.sync(&self.context, frame, self.focused);
        let scope = (frame.flow == Flow::World && !self.menu.visible()).then_some(frame.scope);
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
        self.world.hud.consumes(None)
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
        self.world.ui = ui;
        Some(ui)
    }

    pub(super) fn layout(
        &mut self,
        game: &Controller,
        size: [u32; 2],
        dpi: f64,
    ) -> (Output, Option<Request>) {
        let frame = game.frame();
        if self.menu.visible() {
            return (self.run(&frame, size, dpi), None);
        }
        let raw = self.raw(size, dpi);
        self.world_pass(game, &frame, raw)
    }

    fn world_pass(
        &mut self,
        game: &Controller,
        frame: &Frame<'_>,
        mut raw: egui::RawInput,
    ) -> (Output, Option<Request>) {
        let view = View::new(game, self.world.ui.panel, &self.file.values);
        let mut pass = self.world.hud.begin(&self.context, frame, &mut raw, view);
        let mut output = self.menu.run_with(&self.context, raw, frame, |ui| {
            // 后续领域面板在此使用避开生命警告的区域。
            let _body = pass.show(ui);
        });
        let hud = pass.finish(&self.context);
        if let Some(mut ui) = hud.ui {
            if ui.panel == Panel::Inventory {
                self.warn("背包尚未接入，已返回游戏。".into());
                ui = Ui::default();
            }
            self.input.reset(&self.context);
            self.world.ui = ui;
            output.ui = Some(ui);
        }
        output.cue = hud.cue;
        output.consumed = hud.consumed;
        if self.focused {
            self.blocked = hud.consumed && !self.modal();
        }
        (output, hud.request)
    }
}

impl Controls {
    /// 在事件前、焦点改变和 tick 后调用。set_ui 可更新作用域，随后重新取帧。
    pub fn sync_ui(&mut self, pointer: &impl Pointer) {
        while let Some(ui) = self.ui.sync_world(&self.game.frame()) {
            let effects = self.game.set_ui(ui);
            self.apply(effects, pointer);
        }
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
        let effects = request.dispatch(&mut self.ui.world.hud, &mut self.game);
        self.apply(effects, pointer);
    }
}
