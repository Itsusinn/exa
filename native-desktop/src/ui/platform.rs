//! 仅普通窗口允许访问系统。虚拟输入读写自己的文本，完全跳过窗口后端。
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
        if self.mode == Mode::Virtual {
            return Some(self.clipboard.clone());
        }
        system::paste()
    }

    pub fn commands(&mut self, output: &PlatformOutput, copy: bool) {
        for command in &output.commands {
            match command {
                OutputCommand::CopyText(_) if !copy => {}
                OutputCommand::CopyText(text) if self.mode == Mode::Virtual => {
                    self.clipboard.clone_from(text)
                }
                OutputCommand::CopyText(text) => system::copy(text),
                OutputCommand::TextSelectionSettled(_) => {}
                _ => eprintln!("当前窗口仅支持文本剪贴板"),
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
        // 捕获与显示状态只归 Owner 管理。这里只同步普通指针形状。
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

mod system {
    pub fn paste() -> Option<String> {
        if cfg!(test) {
            panic!("测试不得访问系统剪贴板");
        }
        clipboard_win::get_clipboard_string()
            .inspect_err(|e| eprintln!("读取剪贴板失败 {e:?}"))
            .ok()
    }

    pub fn copy(text: &str) {
        if cfg!(test) {
            panic!("测试不得写入系统剪贴板");
        }
        if let Err(e) = clipboard_win::set_clipboard_string(text) {
            eprintln!("写入剪贴板失败 {e:?}");
        }
    }
}
