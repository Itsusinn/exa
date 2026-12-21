use crate::ui::Status;
use exa_desktop::{Owner, Pointer};
use exa_native_client::{
    controller::Effects,
    input::{Command as Action, Cursor, Edge, Event, Key, Mode, Panel},
    inventory::Shortcut,
    Command, Controller, Flow,
};
use exa_native_ui::hud::Open;
use winit::window::{CursorGrabMode, Window};

#[cfg(test)]
mod tests;

pub struct SystemPointer<'a>(pub &'a Window);

impl Pointer for SystemPointer<'_> {
    fn grab(&self) -> Result<(), String> {
        if !self.0.has_focus() {
            return Err("窗口已失焦".into());
        }
        self.0
            .set_cursor_grab(CursorGrabMode::Locked)
            .or_else(|_| self.0.set_cursor_grab(CursorGrabMode::Confined))
            .map_err(|e| format!("无法捕获光标 {e}"))?;
        self.0.set_cursor_visible(false);
        Ok(())
    }

    fn restore(&self) -> Result<(), String> {
        self.0.set_cursor_visible(true);
        self.0
            .set_cursor_grab(CursorGrabMode::None)
            .map_err(|e| format!("无法释放光标 {e}"))
    }
}

pub struct Controls {
    pub game: Controller,
    pub ui: Status,
    pub mode: Mode,
    owner: Owner,
    pub focused: bool,
}

impl Controls {
    pub fn new(game: Controller, mode: Mode, mut ui: Status) -> Self {
        ui.sync(&game.frame());
        Self {
            game,
            mode,
            ui,
            owner: Owner::new(mode),
            focused: false,
        }
    }

    pub fn focus(&mut self, focused: bool, pointer: &impl Pointer) {
        self.focused = focused;
        self.ui.focus(focused);
        let effects = self.game.focus(focused);
        self.apply(effects, pointer);
        self.sync_ui(pointer);
        if !focused {
            self.restore(pointer);
        }
    }

    pub fn restore(&mut self, pointer: &impl Pointer) {
        if let Err(e) = self.owner.release(pointer) {
            self.ui.warn(e);
        }
    }

    pub fn send(&mut self, event: Event<'_>, consumed: bool, pointer: &impl Pointer) -> bool {
        let cancel = self.focused
            && !consumed
            && self.game.frame().flow == Flow::Entering
            && matches!(
                event,
                Event::Key {
                    logical: Key::Escape,
                    edge: Edge::Press,
                    ..
                }
            );
        let effects = self.game.event(event, consumed || cancel);
        let handled = consumed || cancel || effects != Effects::default();
        self.apply(effects, pointer);
        if cancel {
            let effects = self.game.disconnect();
            self.apply(effects, pointer);
        }
        handled
    }

    pub fn apply(&mut self, effects: Effects<'_>, pointer: &impl Pointer) {
        if let Some(cursor) = effects.cursor {
            let result = self.owner.apply(cursor, pointer);
            if let Cursor::Request(ticket) = cursor {
                let reply = self.game.capture_result(ticket, result.is_ok());
                self.apply(reply, pointer);
            }
            if let Err(e) = result {
                self.ui.warn(e);
            }
        }
        if effects.cancel_route {
            self.ui.warn("已取消铺管".into());
        }
        if let Some(mut intent) = effects.intent {
            if matches!(
                intent.command,
                Action::Gather | Action::UseSlot(_) | Action::ClaimProvisions | Action::ToggleRest
            ) {
                match intent.inventory.take() {
                    Some(Shortcut::Submit(action)) => {
                        let reply = self.game.dispatch(intent.scope, Command::Inventory(action));
                        self.apply(reply, pointer);
                    }
                    _ => self.ui.warn("当前无法执行此生存操作".into()),
                }
            } else if intent.command == Action::Open(Panel::Pause) {
                self.pause(pointer);
            } else if intent.command == Action::StartCommand {
                self.journal(intent.scope, Open::Slash, pointer);
            } else if matches!(
                intent.command,
                Action::Open(Panel::Inventory | Panel::Journal)
            ) {
                // 背包接入前由 Tab 临时直达记录，离线也能只读查看。
                self.journal(intent.scope, Open::Journal, pointer);
            } else {
                self.ui
                    .warn(format!("此操作的界面尚未接入 {:?}", intent.command));
            }
        }
        if let Some(Err(error)) = effects.dispatch {
            self.ui.warn(format!("操作未提交 {error:?}"));
        }
    }
}
