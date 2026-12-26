//! Keep the window context, original settings text and painter glyph atlas across scene changes.
use super::{input::Input, platform::Platform, world::World};
use crate::sound::Sound;
use exa_client_runtime::{
    audio::Cue,
    input::{Capture, Focus, Mode, Panel},
    settings::{Paths, SettingsFile, Startup},
    weather, Controller, Flow, Frame,
};
use exa_ui::{egui, theme, Menu, Output};
use std::{io, sync::mpsc, time::Instant};
use winit::{event::WindowEvent, window::Window};

#[test]
fn menu_edit_during_tutorial_save_keeps_both_preferences() {
    use super::tests::Driver;
    use exa_ui::Action;

    let mut d = Driver::new(&[]);
    let mut out = d.layout();
    let ui = &mut d.controls.ui;
    let mut menu = ui.file.values.clone();
    menu.motion = false;
    out.action = Some(Action::Settings(menu));
    let (tx, rx) = mpsc::sync_channel(1);
    ui.file.values.survival_tutorial_complete = true;
    let mut saving = ui.file.clone();
    ui.tutorial_save = Some(TutorialWrite {
        result: rx,
        menu_queued: false,
    });
    assert!(!d.finish(out));
    assert!(d.controls.ui.settings_pending());
    assert!(d.controls.ui.tutorial_save.as_ref().unwrap().menu_queued);
    assert!(saving.save_tutorial_completion().unwrap());
    tx.send(Ok(saving)).unwrap();
    let ui = &mut d.controls.ui;
    assert!(!ui.settings_pending());
    let file = SettingsFile::open(&ui.paths.settings).unwrap();
    assert!(file.values.survival_tutorial_complete && !file.values.motion);
    assert_eq!(file.values, ui.file.values);
}

// Menu edits are deferred only while a tutorial write owns the file.
struct TutorialWrite {
    result: mpsc::Receiver<io::Result<SettingsFile>>,
    menu_queued: bool,
}

pub(crate) struct Status {
    #[cfg(feature = "mcp")]
    pub(super) automation: Option<super::automation::Layout>,
    pub context: egui::Context,
    pub menu: Menu,
    pub file: SettingsFile,
    tutorial_save: Option<TutorialWrite>,
    pub(super) paths: Paths,
    pub platform: Platform,
    pub input: Input,
    pub(super) world: World,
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
            #[cfg(feature = "mcp")]
            automation: (cfg!(test) && mode == Mode::Virtual).then(Default::default),
            context: egui::Context::default(),
            menu: Menu::new(start, &file.values),
            sound: Sound::new(mode),
            file,
            tutorial_save: None,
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

    /// Only a presented world can teach the tutorial. Serialize menu edits with the one
    /// background write so the external-change check always sees our latest file.
    pub(super) fn save_settings(&mut self, menu_save: bool) {
        if self.world.hud.tutorial_complete() && !self.file.values.survival_tutorial_complete {
            self.file.values.survival_tutorial_complete = true;
            let mut file = self.file.clone();
            let (tx, rx) = mpsc::sync_channel(1);
            match std::thread::Builder::new()
                .name("exa-tutorial-settings".into())
                .spawn(move || {
                    let _ = tx.send(file.save_tutorial_completion().map(|_| file));
                }) {
                Ok(_) => {
                    self.tutorial_save = Some(TutorialWrite {
                        result: rx,
                        menu_queued: false,
                    })
                }
                Err(error) => self.menu.saved(Err(error)),
            }
        }
        if let Some(write) = &mut self.tutorial_save {
            write.menu_queued |= menu_save;
            self.settings_pending();
        } else if menu_save {
            self.menu.saved(self.file.save());
        }
    }

    pub(crate) fn settings_pending(&mut self) -> bool {
        let Some(write) = &self.tutorial_save else {
            return false;
        };
        let result = match write.result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return true,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(io::Error::other("Settings worker stopped"))
            }
            Ok(result) => result,
        };
        let menu_queued = write.menu_queued;
        self.tutorial_save = None;
        match result {
            Ok(mut saved) => {
                saved.values = self.file.values.clone();
                self.file = saved;
            }
            Err(error) => self.menu.saved(Err(error)),
        }
        if menu_queued {
            self.menu.saved(self.file.save());
        }
        false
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
            settings: &self.file.values,
            focused: self.focused,
            menu_visible: self.menu.visible(),
            gi_ready,
        };
        // Reuse this frame's projection without updating the clock or surface again.
        let projection = self.sound.present(
            game,
            options,
            elapsed,
            self.start.elapsed().as_millis() as u64,
        );
        self.world.weather = projection.as_ref().map(|p| p.weather);
        projection
    }

    pub fn audio(&mut self, frame: &Frame<'_>, cue: Option<Cue>) {
        let options = weather::Options {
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
                Panel::Tasks => "任务 · T 返回背包",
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
        let status = exa_ui::menu::connection_feedback(f.status);
        let next = format!("exa · {hint}  {status}  {}", self.notice);
        if next != self.title {
            window.set_title(&next);
            self.title = next;
        }
    }

    pub fn focus(&mut self, focused: bool) {
        if !focused {
            #[cfg(feature = "mcp")]
            if let Some(layout) = &mut self.automation {
                layout.invalidate();
            }
            self.menu.cancel_binding();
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
                    || self.world.searching_recipes()
                    || self.world.ui.panel == Panel::Build && self.world.build.editing
                    || self.world.ui.panel == Panel::Design && self.world.design.editing
            }
    }

    pub fn consumes(&self) -> bool {
        self.menu.visible() || self.modal() || self.blocked || !self.focused
    }

    pub fn event(&mut self, event: &WindowEvent, capture: Capture) -> bool {
        // The non-modal HUD only needs its own shortcut. Keep gameplay keys out of egui.
        let help = matches!(event, WindowEvent::KeyboardInput { event, .. }
            if event.logical_key == winit::keyboard::NamedKey::F1);
        if self.focused
            && (!self.blocked && (self.menu.visible() || self.modal() || help)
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
