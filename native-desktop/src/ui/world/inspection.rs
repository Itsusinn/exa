//! E 页保留事件当下的目标。过程控制与供电供水共用一次布局和一次呈现交接。
use super::{Controls, Panel, Pointer, Request, Scope, Status, Ui};
use exa_native_client::{
    audio::Cue,
    controller::{Effects, Intent},
    input::Focus,
    inspection::Target,
    Controller,
};
use exa_native_ui::{
    egui,
    inspection::{self, Inspection},
    utility::{self, Utility},
    Output,
};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Page {
    ui: Inspection<utility::Action>,
    utility: Utility,
    opening: bool,
    layout: u64,
    unpresented: bool,
    restore_focus: bool,
}

pub(crate) struct Action {
    layout: u64,
    scope: Scope,
    target: Option<Target>,
    request: Option<inspection::Request<utility::Action>>,
    next: Option<Ui>,
    unavailable: bool,
}

fn controls() -> Ui {
    Ui {
        panel: Panel::Inspection,
        focus: Focus::Control,
        ..Ui::default()
    }
}

impl Controls {
    /// 只有背包交还的设备快捷键会到这里。开页失败时不改变捕获或输入归属。
    pub fn open_inspection(&mut self, intent: &Intent<'_>, pointer: &impl Pointer) {
        self.sync_ui(pointer);
        if self.ui.consumes() {
            return;
        }
        let Ok(effects) = self.game.open_inspection(intent) else {
            self.ui.warn("设备已变化或无法检查，请重新瞄准。".into());
            return;
        };
        self.apply(effects, pointer);
        self.ui.input.reset(&self.ui.context);
        self.ui.world.page(controls());
        let page = &mut self.ui.world.inspection;
        page.opening = true;
        // open_inspection 已释放捕获，初始焦点仍为 None。先启用按钮导航再接收同批输入。
        let effects = page.ui.set_ui(&mut self.game, controls());
        self.apply(effects, pointer);
        self.sync_ui(pointer);
    }
}

impl Page {
    pub fn reset(&mut self) {
        self.ui.reset();
        self.utility.reset();
        self.opening = false;
        self.unpresented = false;
        self.restore_focus = false;
    }

    // 即使没有按钮请求，丢失的按下帧也不能与下一帧的释放配对。
    // 保留 Utility 的原地连击保护，已发请求仍由会话追踪。
    fn discard_unpresented(&mut self) {
        if std::mem::take(&mut self.unpresented) {
            self.restore_focus = !self.ui.discard_unpresented();
        }
    }

    pub fn intent(&mut self, intent: &Intent<'_>) {
        self.discard_unpresented();
        self.ui.intent(intent);
    }

    /// 在借用 Frame 之前调用。begin_with 还会按完整 Target 筛选补充行。
    pub fn supplement(
        &mut self,
        game: &mut Controller,
        raw: &mut egui::RawInput,
    ) -> Option<inspection::Supplement<utility::Action>> {
        self.discard_unpresented();
        self.utility.supplement(game, raw)
    }

    pub fn begin<'a>(
        &'a mut self,
        game: &'a Controller,
        raw: &mut egui::RawInput,
        sound: bool,
        v5: bool,
        extra: Option<inspection::Supplement<utility::Action>>,
    ) -> inspection::Pass<'a, utility::Action> {
        self.layout = self.layout.wrapping_add(1);
        self.unpresented = true;
        self.ui.begin_with(game, raw, sound, v5, extra)
    }

    pub fn collect(
        &mut self,
        result: inspection::Output<utility::Action>,
        output: &mut Output,
        game: &Controller,
        focus: Focus,
        sound: bool,
    ) -> Option<Request> {
        output.consumed |= result.consumed;
        let opening = std::mem::take(&mut self.opening);
        output.cue = result
            .cue
            .or_else(|| (opening && sound && result.error.is_none()).then_some(Cue::Click));
        let restore = std::mem::take(&mut self.restore_focus) && focus == Focus::Text;
        let next = result.ui.or_else(|| restore.then(controls));
        if result.request.is_none() && next.is_none() {
            return None;
        }
        Some(Request::Inspection(Box::new(Action {
            layout: self.layout,
            scope: result.scope,
            target: game.inspection_target(),
            request: result.request,
            next,
            unavailable: result.error.is_some(),
        })))
    }
}

impl Status {
    /// 在 finish_ui 调用，空闲帧和只有鼠标按下的帧也需交接。
    pub(in crate::ui) fn inspection_presented(&mut self) {
        let page = &mut self.world.inspection;
        if std::mem::take(&mut page.unpresented) {
            page.ui.presented();
        }
    }

    pub(super) fn dispatch_inspection(
        &mut self,
        game: &mut Controller,
        action: Action,
    ) -> Effects<'static> {
        let page = &mut self.world.inspection;
        if !self.focused
            || self.menu.visible()
            || self.world.hud.consumes(None)
            || self.world.ui.panel != Panel::Inspection
            || !page.unpresented
            || page.layout != action.layout
            || game.frame().scope != action.scope
            || game.inspection_target() != action.target
        {
            return Effects::default();
        }
        if let Some(request) = action.request {
            if let Err(error) = page.utility.dispatch(request, &mut page.ui, game) {
                // 页面提供具体诊断，不在标题栏重复报错。
                eprintln!("设备操作未提交 {error:?}");
            }
        }
        let Some(next) = action.next else {
            return Effects::default();
        };
        self.input.reset(&self.context);
        let effects = page.ui.set_ui(game, next);
        if next.panel == Panel::Inspection {
            // 数字编辑切焦点会换作用域。只保留检查页重新绑定的状态。
            self.world.ui = next;
            self.world.scope = Some(game.frame().scope);
        } else {
            self.world.page(next);
            self.blocked = true;
            if action.unavailable {
                self.warn("设备已不可用，请重新瞄准。".into());
            }
        }
        effects
    }
}
