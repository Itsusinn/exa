use crate::ui::Status;
use exa_desktop::{Owner, Pointer};
use exa_native_client::{
    controller::Effects,
    input::{Command as Action, Cursor, Edge, Event, Key, Mode, Panel},
    inventory::Shortcut,
    Controller, Flow,
};
use exa_native_ui::hud::Open;
use winit::window::{CursorGrabMode, Window};

#[cfg(test)]
mod tests;

pub struct SystemPointer<'a>(pub &'a Window);

impl Pointer for SystemPointer<'_> {
    fn grab(&self) -> Result<(), String> {
        if !self.0.has_focus() {
            return Err("Window lost focus".into());
        }
        self.0
            .set_cursor_grab(CursorGrabMode::Locked)
            .or_else(|_| self.0.set_cursor_grab(CursorGrabMode::Confined))
            .map_err(|e| format!("Failed to capture cursor: {e}"))?;
        self.0.set_cursor_visible(false);
        Ok(())
    }

    fn restore(&self) -> Result<(), String> {
        self.0.set_cursor_visible(true);
        self.0
            .set_cursor_grab(CursorGrabMode::None)
            .map_err(|e| format!("Failed to release cursor: {e}"))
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
            self.ui.warn("Could not release the pointer", e);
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

    /// Feed a local acceptance event through the same controller path as a real
    /// event. The caller owns the event queue and is responsible for pacing it.
    #[cfg(feature = "mcp")]
    pub fn mcp_event(&mut self, event: Event<'_>, pointer: &impl Pointer) -> bool {
        self.sync_ui(pointer);
        self.translated(event, false, false, pointer)
    }

    pub fn apply(&mut self, effects: Effects<'_>, pointer: &impl Pointer) {
        if let Some(cursor) = effects.cursor {
            let result = self.owner.apply(cursor, pointer);
            if let Cursor::Request(ticket) = cursor {
                let reply = self.game.capture_result(ticket, result.is_ok());
                self.apply(reply, pointer);
            }
            if let Err(e) = result {
                self.ui.warn("Could not apply the cursor request", e);
            }
        }
        // Cancel dismisses the local tool. Construction hints show server waits and responses.
        if let Some(intent) = effects.intent.and_then(|i| self.ui.panel_intent(i)) {
            if matches!(intent.inventory, Some(Shortcut::Inspect { .. })) {
                self.open_inspection(&intent, pointer);
            } else if intent.command == Action::Open(Panel::Pause) {
                self.pause(pointer);
            } else if intent.command == Action::Open(Panel::Frontier) {
                self.open_frontier(intent.scope, pointer);
            } else if intent.command == Action::Open(Panel::Build) {
                self.open_build(&intent, pointer);
            } else if intent.command == Action::Open(Panel::Design) {
                self.open_design(&intent, pointer);
            } else if intent.command == Action::StartCommand {
                self.journal(intent.scope, Open::Slash, pointer);
            } else if intent.command == Action::Open(Panel::Journal) {
                self.journal(intent.scope, Open::Journal, pointer);
            } else {
                self.ui.warn(
                    "No panel handler for this action",
                    format!("此操作的界面尚未接入 {:?}", intent.command),
                );
            }
        }
        if let Some(Err(_)) = effects.dispatch {
            // The HUD or owning panel supplies context. Keep transport diagnostics out of the title.
            self.ui.warn(
                "Command submission failed",
                "操作未提交，请核对当前状态后重试。".into(),
            );
        }
    }
}
