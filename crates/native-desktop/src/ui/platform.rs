//! Only regular windows access the system. Virtual input uses private text storage and skips the backend.
use exa_native_client::input::Mode;
use exa_native_ui::egui::{CursorIcon, OutputCommand, PlatformOutput};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    window::{CursorIcon as Icon, Window},
};

pub(crate) struct Platform {
    mode: Mode,
    clipboard: String,
    ime: bool,
    cursor: Option<Icon>,
}

impl Platform {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            clipboard: String::new(),
            ime: false,
            cursor: None,
        }
    }

    pub fn paste(&self) -> Option<String> {
        #[cfg(windows)]
        if self.mode == Mode::Native {
            return system::paste();
        }
        Some(self.clipboard.clone())
    }

    pub fn commands(&mut self, output: &PlatformOutput, copy: bool) {
        for command in &output.commands {
            match command {
                OutputCommand::CopyText(_) if !copy => {}
                #[cfg(windows)]
                OutputCommand::CopyText(text) if self.mode == Mode::Native => system::copy(text),
                OutputCommand::CopyText(text) => self.clipboard.clone_from(text),
                OutputCommand::TextSelectionSettled(_) => {}
                _ => eprintln!("Window supports only text clipboard data"),
            }
        }
    }

    pub fn blur(&mut self, window: &Window) {
        if self.mode == Mode::Native && self.ime {
            window.set_ime_allowed(false);
            self.ime = false;
        }
    }

    pub fn update(&mut self, window: &Window, output: &PlatformOutput, scale: f32, editing: bool) {
        if self.mode == Mode::Virtual {
            return;
        }
        // Owner controls capture and visibility. Only sync the regular pointer shape here.
        let icon = match output.cursor_icon {
            CursorIcon::PointingHand => Icon::Pointer,
            CursorIcon::Text => Icon::Text,
            CursorIcon::ResizeHorizontal => Icon::EwResize,
            CursorIcon::Grab => Icon::Grab,
            CursorIcon::Grabbing => Icon::Grabbing,
            _ => Icon::Default,
        };
        if self.cursor != Some(icon) {
            window.set_cursor(icon);
            self.cursor = Some(icon);
        }
        if !editing
            || output
                .ime
                .as_ref()
                .is_some_and(|i| i.should_interrupt_composition)
        {
            self.blur(window);
        }
        if editing {
            if !self.ime {
                window.set_ime_allowed(true);
                self.ime = true;
            }
            if let Some(ime) = &output.ime {
                let rect = ime.cursor_rect;
                window.set_ime_cursor_area(
                    PhysicalPosition::new(rect.left() * scale, rect.top() * scale),
                    PhysicalSize::new(
                        (rect.width() * scale).ceil().max(1.) as u32,
                        (rect.height() * scale).ceil().max(1.) as u32,
                    ),
                );
            }
        }
    }
}

#[cfg(windows)]
mod system {
    pub fn paste() -> Option<String> {
        if cfg!(test) {
            panic!("Tests must not access the system clipboard");
        }
        clipboard_win::get_clipboard_string()
            .inspect_err(|e| eprintln!("Clipboard read failed: {e:?}"))
            .ok()
    }

    pub fn copy(text: &str) {
        if cfg!(test) {
            panic!("Tests must not write to the system clipboard");
        }
        if let Err(e) = clipboard_win::set_clipboard_string(text) {
            eprintln!("Clipboard write failed: {e:?}");
        }
    }
}
