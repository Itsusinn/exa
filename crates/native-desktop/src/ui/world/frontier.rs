//! V owns local input only. Collapse preserves inspection and dialog. Receive receipts even on ticks without drawing.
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

    /// The world checks identity, life and focus. Keep V across scope changes only when seat waiting starts or ends.
    pub fn invalidated(&mut self, pending: bool, changed: bool) -> bool {
        if self.seat_pending == pending {
            return changed;
        }
        self.seat_pending = pending;
        // Boarding may skip all pending frames. Discard stale actions even if pending matches across draws.
        self.ui.reset();
        self.closing
    }

    pub fn opening_cue(&mut self, sound: bool) -> Option<Cue> {
        (std::mem::take(&mut self.opening) && sound).then_some(Cue::Click)
    }
}

impl Controls {
    /// Advance once for all display modes before branching on rendering or pause.
    pub fn tick_world(&mut self, elapsed: f32, pointer: &impl Pointer) {
        let effects = self.game.tick(elapsed);
        self.apply(effects, pointer);
        self.ui.world.frontier.ui.observe(&mut self.game);
        self.sync_ui(pointer);
    }

    /// Accept Open only after Controller releases capture. Transfer input immediately to support collapse before the first frame.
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
    // The HUD supplies driving prompts. Reserve the upper banner for health warnings and keep gathering and food hints without targets.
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
        (Target::Vehicle(_), Some(Equipment { .. })) => "V 检查车辆    E 查看设备",
        (Target::Resident(_), Some(Equipment { .. })) => "V 与居民交谈    E 查看设备",
        (Target::Vehicle(_), None) => "V 检查车辆",
        (Target::Resident(_), None) => "V 与居民交谈",
    };
    Hint {
        text,
        invalid: false,
    }
}
