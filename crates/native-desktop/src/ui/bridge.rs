//! Only successful presentation commits a UI action once. This code neither advances simulation nor creates windows.
use crate::{controls::Controls, keys::Keys};
use exa_desktop::Pointer;
use exa_native_client::{audio::Cue, input::Mode, Flow};
use exa_native_ui::{Action, Output};
use winit::{event::WindowEvent, window::Window};

impl Controls {
    /// System and virtual events share this entry. Forward releases even when the menu consumed the press.
    pub fn route(
        &mut self,
        event: &WindowEvent,
        keys: &mut Keys,
        dpi: f64,
        pointer: &impl Pointer,
    ) {
        self.sync_ui(pointer);
        let consumed = self.ui.event(event, self.game.capture());
        keys.translate(event, dpi, |event, skip| {
            self.translated(event, consumed, skip, pointer)
        });
    }

    pub fn pause(&mut self, pointer: &impl Pointer) {
        self.sync_ui(pointer);
        if self.ui.modal() {
            return;
        }
        if let Some(ui) = self.ui.menu.pause() {
            let effects = self.game.set_ui(ui);
            self.apply(effects, pointer);
            self.sync_ui(pointer);
            self.ui.audio(&self.game.frame(), Some(Cue::Click));
        }
    }

    fn start_from_menu(
        &mut self,
        start: &exa_native_client::settings::Startup,
    ) -> std::io::Result<exa_native_client::controller::Effects<'static>> {
        #[cfg(feature = "mcp")]
        if let Some(root) = self.ui.automation.as_ref().and_then(|l| l.root.as_deref()) {
            crate::mcp::check_menu(start, root).map_err(std::io::Error::other)?;
        }
        self.game.start(start, start.launch.mode)
    }

    /// Return whether exit was requested. Cancel before counting the frame to prevent a cancelled connection on frame two.
    pub fn finish_ui(
        &mut self,
        output: Output,
        menu_drawn: bool,
        window: Option<&Window>,
        pointer: &impl Pointer,
    ) -> bool {
        let Output {
            full,
            ui,
            action,
            cue,
            ..
        } = output;
        let copy = self.ui.input.take_copy() && self.ui.editing();
        if self.focused {
            self.ui.platform.commands(&full.platform_output, copy);
            if let Some(window) = window.filter(|_| self.mode == Mode::Native) {
                self.ui.platform.update(
                    window,
                    &full.platform_output,
                    full.pixels_per_point,
                    self.ui.editing(),
                );
            }
        }
        if let Some(ui) = ui {
            let effects = self.game.set_ui(ui);
            self.apply(effects, pointer);
        }
        let mut closing = false;
        let save = matches!(action, Some(Action::Settings(_)));
        match action {
            Some(Action::Start(start)) => match self.start_from_menu(&start) {
                Ok(effects) => self.apply(effects, pointer),
                Err(e) => {
                    self.ui.menu.error(format!("无法进入世界。{e}"));
                    let effects = self.game.set_ui(self.ui.menu.ui());
                    self.apply(effects, pointer);
                }
            },
            Some(Action::Disconnect) => {
                let effects = self.game.disconnect();
                self.apply(effects, pointer);
            }
            Some(Action::RequestExit) => {
                closing = true;
                let effects = self.game.request_exit();
                self.apply(effects, pointer);
                self.restore(pointer);
            }
            Some(Action::Settings(mut settings)) => {
                settings.survival_tutorial_complete |=
                    self.ui.file.values.survival_tutorial_complete;
                self.game.apply_settings(&settings);
                self.ui.file.values = settings;
            }
            None => {}
        }
        self.ui.audio(&self.game.frame(), cue);
        self.ui.save_settings(save);
        if menu_drawn && matches!(self.game.frame().flow, Flow::Home | Flow::Entering) {
            let effects = self.game.menu_presented();
            self.apply(effects, pointer);
        }
        self.sync_ui(pointer);
        self.ui.inspection_presented();
        self.ui.poll_build(&mut self.game);
        self.ui.poll_design(&mut self.game, true);
        #[cfg(feature = "mcp")]
        if let Some(layout) = &mut self.ui.automation {
            layout.presented = true;
        }
        closing
    }
}
