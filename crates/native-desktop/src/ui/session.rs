//! Keep the window context, original settings text and painter glyph atlas across scene changes.
use super::{input::Input, platform::Platform, world::World};
use crate::sound::Sound;
use exa_native_client::{
    audio::Cue,
    input::{Capture, Focus, Mode, Panel},
    settings::{Features, Paths, SettingsFile, Startup},
    weather, Controller, Flow, Frame,
};
use exa_native_ui::{egui, theme, Menu, Output};
use std::time::Instant;
use winit::{event::WindowEvent, window::Window};

pub(crate) struct Status {
    pub context: egui::Context,
    pub menu: Menu,
    pub file: SettingsFile,
    pub(super) paths: Paths,
    pub platform: Platform,
    pub input: Input,
    pub(super) world: World,
    pub(super) features: Features,
    pub sound: Sound,
    start: Instant,
    pub(super) focused: bool,
    pub(super) blocked: bool,
    title: String,
    notice: String,
}

impl Status {
    pub fn new(start: &Startup, file: SettingsFile, mode: Mode) -> Self {
        Self {
            context: egui::Context::default(),
            menu: Menu::new(start, &file.values),
            features: start.features.clone(),
            sound: Sound::new(mode),
            file,
            paths: start.paths.clone(),
            platform: Platform::new(mode),
            input: Input::default(),
            world: World::default(),
            start: Instant::now(),
            focused: false,
            blocked: false,
            title: String::new(),
            notice: String::new(),
        }
    }

    pub fn water_enabled(&self) -> bool {
        self.features.water
    }

    pub fn layered_horizon(&self) -> bool {
        self.features.v9
    }

    pub fn install(&mut self) -> std::io::Result<()> {
        #[cfg(target_os = "linux")]
        return theme::fonts::install_linux(&self.context);
        #[cfg(not(target_os = "linux"))]
        theme::fonts::install_windows(&self.context)
    }

    pub fn environment(
        &mut self,
        game: &Controller,
        elapsed: f32,
        gi_ready: bool,
    ) -> Option<weather::Projection<'_>> {
        let options = weather::Options {
            features: &self.features,
            settings: &self.file.values,
            focused: self.focused,
            menu_visible: self.menu.visible(),
            gi_ready,
        };
        // Reuse this frame's projection without updating the clock or surface again.
        self.sound.present(
            game,
            options,
            elapsed,
            self.start.elapsed().as_millis() as u64,
        )
    }

    pub fn audio(&mut self, frame: &Frame<'_>, cue: Option<Cue>) {
        let options = weather::Options {
            features: &self.features,
            settings: &self.file.values,
            focused: self.focused,
            menu_visible: self.menu.visible(),
            gi_ready: false,
        };
        self.sound
            .event(frame, options, cue, self.start.elapsed().as_millis() as u64);
    }

    pub fn warn(&mut self, diagnostic: &'static str, message: String) {
        eprintln!("{diagnostic}");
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
            Flow::World if self.world.ui.panel != Panel::None => match self.world.ui.panel {
                Panel::Journal => "行动记录 · Esc 关闭",
                Panel::Body => "身体状况 · B 返回背包",
                Panel::Craft => "随身制作 · C 返回背包",
                Panel::Frontier => "车辆与居民 · V 或 Esc 收起",
                Panel::Build => "建造规格 · F6 切换 · Esc 取消",
                Panel::Inspection => "设备检查 · Tab 切换 · Esc 关闭",
                Panel::Design => "蒸馏设计 · F6 切换 · Esc 关闭",
                Panel::Chest => "容器 · Esc 取消选择或关闭",
                Panel::RequestingChest => "正在打开容器 · Esc 取消",
                Panel::Inventory => "背包 · Esc 取消选择或关闭",
                _ => "按 Esc 返回游戏",
            },
            Flow::World if capture == Capture::Captured => "Tab 背包 · Esc 游戏菜单",
            Flow::World => "左击画面控制视角 · Tab 背包",
        };
        let status = exa_native_ui::menu::connection_feedback(f.status);
        let next = format!("exa · {hint}  {status}  {}", self.notice);
        if next != self.title {
            window.set_title(&next);
            self.title = next;
        }
    }

    pub fn focus(&mut self, focused: bool) {
        if !focused {
            self.sound.silence();
            self.input.reset(&self.context);
            self.input = Input::default();
            self.blocked = true;
        } else if self.blocked {
            // egui temporarily inserts preedit text. Undo it on focus regain because unfocused menus ignore input.
            self.input.cancel_preedit();
        }
        self.focused = focused;
    }

    pub fn sync(&mut self, frame: &Frame<'_>) {
        let previous = self.menu.panel();
        self.menu.sync(frame);
        if previous != self.menu.panel() {
            self.input.reset(&self.context);
        }
    }

    pub fn editing(&self) -> bool {
        self.focused
            && if self.menu.visible() {
                self.menu.ui().focus == Focus::Text
            } else {
                matches!(self.world.ui.focus, Focus::Chat | Focus::Text)
                    || self.world.ui.panel == Panel::Build && self.world.build.editing
                    || self.world.ui.panel == Panel::Design && self.world.design.editing
            }
    }

    pub fn consumes(&self) -> bool {
        self.menu.visible() || self.modal() || self.blocked || !self.focused
    }

    pub fn event(&mut self, event: &WindowEvent, capture: Capture) -> bool {
        if self.focused
            && (!self.blocked && (self.menu.visible() || self.modal())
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
        self.consumes() || self.hit(event, capture)
    }

    pub(super) fn raw(&mut self, size: [u32; 2], dpi: f64) -> egui::RawInput {
        let scale = theme::pixels_per_point(self.file.values.scale, size, dpi as f32);
        self.input.take(
            size,
            scale,
            self.focused,
            self.start.elapsed().as_secs_f64(),
        )
    }

    #[cfg(test)]
    pub fn run(&mut self, frame: &Frame<'_>, size: [u32; 2], dpi: f64) -> Output {
        self.run_with_background(frame, size, dpi, |_| {})
    }

    pub(super) fn run_with_background(
        &mut self,
        frame: &Frame<'_>,
        size: [u32; 2],
        dpi: f64,
        background: impl FnMut(&egui::Context),
    ) -> Output {
        self.sync(frame);
        let raw = self.raw(size, dpi);
        let previous = self.menu.panel();
        let output = self
            .menu
            .run_with_background(&self.context, raw, frame, background, |_| {});
        if previous != self.menu.panel() {
            self.input.reset(&self.context);
        }
        if self.focused {
            self.blocked = output.consumed && self.menu.panel() == Panel::None;
        }
        output
    }
}
