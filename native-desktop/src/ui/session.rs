//! 窗口持有一个上下文和一份设置原文，切换场景时保留两者及绘制器的字形图集。
use super::{input::Input, platform::Platform};
use exa_native_client::{
    audio::{Cue, Mixer},
    input::{Capture, Focus, Mode, Panel},
    settings::{Features, SettingsFile, Startup},
    weather, Controller, Flow, Frame,
};
use exa_native_ui::{egui, theme, Menu, Output};
use std::time::Instant;
use winit::{event::WindowEvent, window::Window};

pub(crate) struct Status {
    pub context: egui::Context,
    pub menu: Menu,
    pub file: SettingsFile,
    pub platform: Platform,
    pub input: Input,
    features: Features,
    weather: weather::Driver,
    mixer: Option<Mixer>,
    start: Instant,
    focused: bool,
    blocked: bool,
    title: String,
    notice: String,
}

impl Status {
    pub fn new(start: &Startup, file: SettingsFile, mode: Mode) -> Self {
        Self {
            context: egui::Context::default(),
            menu: Menu::new(start, &file.values),
            features: start.features.clone(),
            weather: weather::Driver::default(),
            file,
            platform: Platform::new(mode),
            input: Input::default(),
            start: Instant::now(),
            focused: false,
            blocked: false,
            title: String::new(),
            notice: String::new(),
            mixer: None,
        }
    }

    pub fn install(&mut self) -> std::io::Result<()> {
        theme::fonts::install_windows(&self.context)?;
        // 随包资源尚未统一。只尝试程序旁的可选资源，不依赖启动目录。
        if let Some(root) = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|dir| dir.join("audio")))
            .filter(|p| p.is_dir())
        {
            self.mixer = Mixer::load(root, 48_000, 1)
                .inspect_err(|e| eprintln!("无法载入音效 {e}"))
                .ok();
        }
        Ok(())
    }

    pub fn environment(&mut self, game: &Controller, elapsed: f32) {
        self.sync(&game.frame());
        let options = weather::Options {
            features: &self.features,
            settings: &self.file.values,
            focused: self.focused,
            menu_visible: self.menu.visible(),
            gi_ready: false,
        };
        // 当前场景尚未绘制天气。环境投影和世界音使用同一帧与同一份偏好。
        self.weather
            .present(game, options, elapsed, self.mixer.as_mut());
    }

    pub fn audio(&mut self, cue: Option<Cue>) {
        if let Some(mixer) = &mut self.mixer {
            let settings = &self.file.values;
            mixer.configure(
                self.focused,
                settings.world_gain(&self.features),
                settings.ui_sound,
            );
            if let Some(cue) = cue {
                mixer.cue(cue, self.start.elapsed().as_millis() as u64);
            }
        }
    }

    pub fn warn(&mut self, message: String) {
        eprintln!("{message}");
        self.notice = message;
    }

    pub fn title(&mut self, window: &Window, f: &Frame<'_>, capture: Capture) {
        let hint = match f.flow {
            Flow::Home => "主菜单",
            Flow::Entering => "进入中，按 Esc 取消",
            Flow::Stopping => "正在断开并等待保存",
            Flow::Exited => "退出",
            Flow::World if self.menu.visible() => "游戏菜单",
            Flow::World if f.world.dead() => "角色已死亡",
            Flow::World if capture == Capture::Captured => "按 Esc 打开菜单",
            Flow::World => "左击画面控制视角",
        };
        let next = format!("exa · {hint}  {}  {}", f.status, self.notice);
        if next != self.title {
            window.set_title(&next);
            self.title = next;
        }
    }

    pub fn focus(&mut self, focused: bool) {
        if !focused {
            self.input.reset(&self.context);
            self.input = Input::default();
            self.blocked = true;
        } else if self.blocked {
            // egui 会临时将预编辑串放进文本框。无焦点时菜单忽略输入，恢复后再撤销。
            self.input.cancel_preedit();
        }
        self.focused = focused;
        self.audio(None);
    }

    pub fn sync(&mut self, frame: &Frame<'_>) {
        let previous = self.menu.panel();
        self.menu.sync(frame);
        if previous != self.menu.panel() {
            self.input.reset(&self.context);
        }
    }

    pub fn editing(&self) -> bool {
        self.focused && self.menu.ui().focus == Focus::Text
    }

    pub fn consumes(&self) -> bool {
        self.menu.visible() || self.blocked || !self.focused
    }

    pub fn event(&mut self, event: &WindowEvent) -> bool {
        if self.focused
            && !self.blocked
            && (self.menu.visible()
                || matches!(
                    event,
                    WindowEvent::ModifiersChanged(_)
                        | WindowEvent::CursorMoved { .. }
                        | WindowEvent::CursorLeft { .. }
                ))
        {
            self.input.window(event, self.editing(), &self.platform);
        }
        if matches!(
            event,
            WindowEvent::MouseInput { .. } | WindowEvent::KeyboardInput { .. }
        ) {
            self.notice.clear();
        }
        self.consumes()
    }

    pub fn run(&mut self, frame: &Frame<'_>, size: [u32; 2], dpi: f64) -> Output {
        self.sync(frame);
        let scale = theme::pixels_per_point(self.file.values.scale, size, dpi as f32);
        let raw = self.input.take(
            size,
            scale,
            self.focused,
            self.start.elapsed().as_secs_f64(),
        );
        let previous = self.menu.panel();
        // HUD、聊天和领域面板共用此帧。布局可能重入，命令在呈现后统一处理。
        let output = self.menu.run_with(&self.context, raw, frame, |_| {});
        if previous != self.menu.panel() {
            self.input.reset(&self.context);
        }
        if self.focused {
            self.blocked = output.consumed && self.menu.panel() == Panel::None;
        }
        output
    }
}
