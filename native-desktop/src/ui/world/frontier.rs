//! V 页只拥有本地输入。收起不结束检查或对话，回执在无绘制的 tick 也照常接收。
use super::{Capture, Controls, Frame, Panel, Pointer, Scope};
use exa_native_client::{
    audio::Cue,
    controller::Intent,
    frontier::{self, Target},
    input::Command,
    inventory,
};
use exa_native_ui::{
    frontier::Frontier,
    hud::{Hint, View},
};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Page {
    pub ui: Frontier,
    opening: bool,
    closing: bool,
    seat_pending: bool,
}

impl Page {
    pub fn reset(&mut self) {
        self.ui.reset();
        self.opening = false;
        self.closing = false;
        self.seat_pending = false;
    }

    pub fn intent(&mut self, intent: &Intent<'_>) {
        if !self.closing && self.ui.intent(intent) {
            self.closing = intent.command == Command::Close(Panel::Frontier);
        }
    }

    /// 身份、生命和焦点由世界层检查。只有座位等待的起止允许跨作用域保留 V 页。
    pub fn invalidated(&mut self, pending: bool, changed: bool) -> bool {
        if self.seat_pending == pending {
            return changed;
        }
        self.seat_pending = pending;
        // 上下车期间可能一直没画过等待帧。即使两次绘制的 pending 相同也丢掉旧操作。
        self.ui.reset();
        self.closing
    }

    pub fn opening_cue(&mut self, sound: bool) -> Option<Cue> {
        (std::mem::take(&mut self.opening) && sound).then_some(Cue::Click)
    }
}

impl Controls {
    /// 所有显示模式的同一个推进点，在是否绘制、暂停菜单等分支之前调用。
    pub fn tick_world(&mut self, elapsed: f32, pointer: &impl Pointer) {
        let effects = self.game.tick(elapsed);
        self.apply(effects, pointer);
        self.ui.world.frontier.ui.observe(&mut self.game);
        self.sync_ui(pointer);
    }

    /// 只接收控制器已经释放捕获的 Open。立即切换输入归属，首帧之前也能收起。
    pub fn open_frontier(&mut self, scope: Scope, pointer: &impl Pointer) {
        self.sync_ui(pointer);
        if self.ui.consumes() || self.game.frame().scope != scope {
            return;
        }
        let ui = Frontier::ui();
        self.ui.input.reset(&self.ui.context);
        self.ui.world.page(ui);
        self.ui.world.frontier.opening = true;
        let effects = self.game.set_ui(ui);
        self.apply(effects, pointer);
        self.sync_ui(pointer);
    }
}

pub(super) fn hint(frame: &Frame<'_>, view: &mut View<'_>) {
    if view.capture != Capture::Captured || view.panel != Panel::None || frame.seat_pending {
        return;
    }
    // 驾驶提示由 HUD 提供，生命警告独占上方横幅。无目标仍保留采集、饮食等提示。
    if frame
        .world
        .online()
        .and_then(|o| o.scene())
        .and_then(|s| s.driven_by(frame.world.player_id))
        .is_some()
    {
        return;
    }
    if let Some(target) = frontier::hint(frame) {
        view.hint = Some(target_hint(target, view.target));
    }
}

fn target_hint(target: Target, interaction: Option<inventory::Target>) -> Hint<'static> {
    use inventory::Target::{Container, Equipment};
    let text = match (target, interaction) {
        (Target::Vehicle(_), Some(Container(_))) => "V 检查车辆    E 打开容器",
        (Target::Resident(_), Some(Container(_))) => "V 与居民交谈    E 打开容器",
        (Target::Vehicle(_), Some(Equipment { .. })) => "V 检查车辆    设备检查尚未接入",
        (Target::Resident(_), Some(Equipment { .. })) => "V 与居民交谈    设备检查尚未接入",
        (Target::Vehicle(_), None) => "V 检查车辆",
        (Target::Resident(_), None) => "V 与居民交谈",
    };
    Hint {
        text,
        invalid: false,
    }
}
