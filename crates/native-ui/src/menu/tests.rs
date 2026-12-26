//! Production Controller with egui and virtual input. Never report menu presentation or start a server.
use super::*;
use crate::theme;
use egui::{vec2, Event, ImeEvent, Key, Modifiers, PointerButton, Pos2, Rect};
use exa_native_client::{
    input::{self, Button, Capture, Edge},
    settings::{Antialiasing, Particles, Preset, SettingsFile, Shadow, UiScale},
    Controller,
};
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

struct Driver {
    menu: Menu,
    ctx: Context,
    controller: Controller,
    file: SettingsFile,
    pixels: [u32; 2],
    dpi: f32,
    time: f64,
    cue: Option<Cue>,
    focused: bool,
    consumed: bool,
    passes: usize,
}

impl Driver {
    fn new() -> Self {
        Self::with_fonts(true)
    }

    fn with_fonts(use_system: bool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!(
                "m5a-ui-{stamp}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(dir.parent().unwrap()).unwrap();
        fs::create_dir(&dir).unwrap();
        let start = Startup::resolve(["--server", "127.0.0.1:41327"], &dir, Some(&dir), |key| {
            (key == "EXA_SAVE_PATH").then(|| dir.join("isolated.bin").into_os_string())
        })
        .unwrap();
        let (mut controller, file) = Controller::open(&start, input::Mode::Virtual).unwrap();
        assert!(controller.set_identity_path(dir.join("identity")));
        let _ = controller.focus(true);
        let ctx = Context::default();
        // Clean CI may lack Chinese fonts. Only tests may use fallback boxes to exercise controls.
        let installed = if use_system {
            theme::fonts::install_windows(&ctx)
        } else {
            theme::fonts::install(&ctx, &dir)
        };
        if let Err(error) = installed {
            eprintln!("interaction and layout only, glyphs unverified: {error}");
            theme::style(&ctx);
        } else {
            assert!(use_system, "unexpected font in isolated directory");
        }
        let mut driver = Self {
            menu: Menu::new(&start, &file.values),
            ctx,
            controller,
            file,
            pixels: [1280, 800],
            dpi: 1.,
            time: 0.,
            cue: None,
            focused: true,
            consumed: false,
            passes: 0,
        };
        driver.idle();
        driver
    }

    fn send(&mut self, events: Vec<Event>) -> Option<Action> {
        self.inspect(events, |_| {})
    }

    fn inspect(
        &mut self,
        events: Vec<Event>,
        inspect: impl FnOnce(&[egui::epaint::ClippedShape]),
    ) -> Option<Action> {
        self.time += 1. / 30.;
        let ratio = theme::pixels_per_point(self.menu.settings.scale, self.pixels, self.dpi);
        let mut input = RawInput {
            time: Some(self.time),
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(self.pixels[0] as f32, self.pixels[1] as f32) / ratio,
            )),
            events,
            focused: self.focused,
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&input.viewport_id)
            .unwrap()
            .native_pixels_per_point = Some(ratio);
        let mut out = self.menu.run(&self.ctx, input, &self.controller.frame());
        self.passes = out.full.platform_output.num_completed_passes;
        let ppp = out.full.pixels_per_point;
        let shapes = std::mem::take(&mut out.full.shapes);
        inspect(&shapes);
        out.full.drop_without_applying_deltas();
        assert!((ppp - ratio).abs() < 0.001);
        if self.menu.visible() {
            assert!(!self.ctx.tessellate(shapes, ppp).is_empty());
        }
        if let Some(ui) = out.ui {
            let _ = self.controller.set_ui(ui);
        }
        self.consumed = out.consumed;
        self.cue = out.cue;
        out.action
    }

    fn idle(&mut self) {
        assert_eq!(self.send(vec![]), None);
    }

    fn key(&mut self, key: Key) -> Option<Action> {
        self.send(keys(key))
    }

    fn row(&self, name: &str) -> Rect {
        self.menu
            .navigation
            .rows
            .iter()
            .find(|row| row.label == name)
            .unwrap()
            .rect
    }

    fn click_at(&mut self, pos: Pos2) -> Option<Action> {
        let viewport = self.menu.navigation.viewport;
        assert!(
            viewport.contains(pos),
            "control centre {pos:?} outside {viewport:?}"
        );
        let event = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(self.send(vec![Event::PointerMoved(pos), event(true)]), None);
        self.send(vec![event(false)])
    }

    fn click(&mut self, name: &str) -> Option<Action> {
        self.click_at(self.row(name).center())
    }

    fn open(&mut self, name: &str) {
        assert_eq!(self.click(name), None);
        self.idle();
    }

    fn replace(&mut self, event: Event) {
        let mut select = keys(Key::A);
        for e in &mut select {
            if let Event::Key { modifiers, .. } = e {
                modifiers.ctrl = true;
                modifiers.command = true;
            }
        }
        select.push(event);
        assert_eq!(self.send(select), None);
    }
}

fn keys(key: Key) -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
        .to_vec()
}

#[test]
fn binding_capture_handles_conflicts_cancel_focus_and_restore() {
    let mut d = Driver::new();
    let _ = d.controller.start(&d.menu.startup, Mode::Demo).unwrap();
    d.idle();
    let _ = d.controller.set_ui(d.menu.pause().unwrap());
    d.idle();
    d.open("按键绑定");
    d.open("前进");
    assert_eq!(d.key(Key::S), None);
    assert!(d.menu.binding_notice.contains("后退"));
    assert_eq!(d.key(Key::Escape), None);
    assert_eq!(d.menu.panel(), Panel::Bindings);
    d.open("前进");
    let Some(Action::Settings(updated)) = d.key(Key::Q) else {
        panic!("missing settings change")
    };
    assert_eq!(updated.bindings.key(input::Key::W), input::Key::Q);
    d.open("后退");
    d.focused = false;
    d.idle();
    d.focused = true;
    d.idle();
    assert_eq!(d.key(Key::X), None);
    assert_eq!(d.menu.settings, updated);
    assert_eq!(d.key(Key::PageDown), None);
    d.idle();
    assert!(d.menu.navigation.offset > 0.);
    let Some(Action::Settings(defaults)) = d.click("恢复默认按键") else {
        panic!("missing reset")
    };
    assert_eq!(defaults.bindings, input::Bindings::default());
    assert_eq!(d.key(Key::Escape), None);
    assert_eq!(d.menu.panel(), Panel::Pause);
    d.idle();
    assert_eq!(d.menu.focused_label(), Some("按键绑定"));
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "Requires Vulkan and a fresh EXA_HOST_TEST_DIR"]
fn binding_pixels() -> anyhow::Result<()> {
    let mut probe = pollster::block_on(crate::painter::Probe::isolated("bindings"))?;
    let mut d = Driver::new();
    let _ = d.controller.start(&d.menu.startup, Mode::Demo)?;
    d.idle();
    let _ = d.controller.set_ui(d.menu.pause().unwrap());
    d.idle();
    d.open("按键绑定");
    d.open("前进");
    assert_eq!(d.key(Key::S), None);
    let ctx = Context::default();
    theme::style(&ctx);
    theme::fonts::install_for_test(&ctx)?;
    for (size, scale, name) in [([1280, 800], 1.0, "conflict"), ([430, 370], 1.25, "narrow")] {
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(size[0] as f32, size[1] as f32) / scale,
            )),
            focused: true,
            time: Some(d.time + 0.5),
            ..Default::default()
        };
        raw.viewports
            .get_mut(&raw.viewport_id)
            .unwrap()
            .native_pixels_per_point = Some(scale);
        let mut output = d.menu.run(&ctx, raw, &d.controller.frame());
        probe.capture(
            &ctx,
            &mut output.full,
            name,
            size,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        )?;
    }
    Ok(())
}

#[test]
fn missing_font_diagnostic() {
    let mut d = Driver::with_fonts(false);
    let error = theme::fonts::install(&d.ctx, &d.menu.startup.paths.settings).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert!(
        error.to_string().contains("Install")
            && error.to_string().contains("check access permissions"),
        "Missing installation guidance"
    );
    assert!(error.to_string().contains("msyh.ttc"));
    assert!(error.to_string().contains("NotoSansSC-VF.ttf"));
    assert!(error.to_string().contains("settings.cfg"));
    d.open("单人游戏");
    assert_eq!(d.menu.panel(), Panel::SinglePlayer);
    assert!(
        d.menu.focused_label() == Some("沙盒世界"),
        "Expected sandbox focus"
    );
    assert_eq!(d.key(Key::Escape), None);
    d.idle();
    assert!(
        d.menu.focused_label() == Some("单人游戏"),
        "Expected single-player focus"
    );
}

#[test]
fn multiplayer_edit_and_cancel_deferred_controller_start() {
    let mut d = Driver::new();
    assert!(
        d.menu.focused_label() == Some("单人游戏"),
        "Single-player focus was not restored"
    );
    assert_eq!(d.key(Key::ArrowDown), None);
    assert!(
        d.menu.focused_label() == Some("多人游戏"),
        "Expected multiplayer focus"
    );
    assert_eq!(d.key(Key::Enter), None);
    d.idle();
    assert_eq!(d.menu.ui().focus, Focus::Text);
    assert!(
        d.menu.focused_label() == Some("服务器地址与端口"),
        "Expected server endpoint focus"
    );
    d.replace(Event::Text("127.0.0.1:".into()));
    assert_eq!(d.send(vec![Event::Text("41328".into())]), None);
    assert_eq!(d.key(Key::Tab), None);
    assert!(
        d.menu.focused_label() == Some("玩家名称"),
        "Expected player name focus"
    );
    d.replace(Event::Ime(ImeEvent::Commit("林间 7".into())));
    assert_eq!(d.key(Key::Tab), None);
    assert!(
        d.menu.focused_label() == Some("服务器证书 (.der)"),
        "Expected certificate focus"
    );
    d.replace(Event::Text(" ".into()));
    assert_eq!(d.click("连接服务器"), None);
    d.idle();
    assert!(
        d.menu.feedback.contains("证书"),
        "Missing certificate warning"
    );
    let cert = d.menu.startup.paths.settings.with_extension("der");
    d.replace(Event::Text(cert.display().to_string()));
    let Some(Action::Start(start)) = d.click("连接服务器") else {
        panic!("connection not submitted")
    };
    assert_eq!(start.launch.mode, Mode::Multiplayer);
    assert_eq!(start.launch.server, "127.0.0.1:41328");
    assert!(
        start.launch.name == "林间 7",
        "Player name changed during launch"
    );
    assert_eq!(start.launch.certificate, cert);
    let _ = d.controller.start(&start, start.launch.mode).unwrap();
    assert_eq!(d.controller.frame().flow, Flow::Entering);
    d.idle();
    assert_eq!(d.menu.panel(), Panel::Busy);
    assert_eq!(d.click("取消"), Some(Action::Disconnect));
    let _ = d.controller.disconnect();
    d.idle();
    assert_eq!(d.controller.frame().flow, Flow::Home);
    assert!(
        d.menu.focused_label() == Some("多人游戏"),
        "Multiplayer focus was not restored"
    );
}

#[test]
fn modes_errors_back_and_exit() {
    let mut d = Driver::new();
    for (label, mode) in [("生存世界", Mode::Survival), ("沙盒世界", Mode::Sandbox)] {
        d.open("单人游戏");
        let Some(Action::Start(start)) = d.click(label) else {
            panic!("single-player selection not submitted")
        };
        assert_eq!(start.launch.mode, mode);
        assert_eq!(start.paths, d.menu.startup.paths);
        d.menu.error("无法打开世界");
        d.idle();
        assert!(
            d.menu.feedback == "无法打开世界",
            "Missing world load failure"
        );
        assert!(
            d.menu.focused_label() == Some("单人游戏"),
            "Expected single-player focus"
        );
    }
    d.open("多人游戏");
    assert_eq!(d.key(Key::Escape), None);
    d.idle();
    assert!(
        d.menu.focused_label() == Some("多人游戏"),
        "Expected multiplayer focus"
    );
    assert_eq!(d.click("退出游戏"), Some(Action::RequestExit));
    let _ = d.controller.request_exit();
    d.idle();
    assert_eq!(d.controller.frame().flow, Flow::Exited);
}

#[test]
fn settings_relayout_once_numeric_input_and_save() {
    let mut d = Driver::new();
    d.open("设置");
    d.ctx.on_end_pass(
        "force another layout pass",
        std::sync::Arc::new(|ui| {
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("Check repeated layout");
            }
        }),
    );
    assert!(
        matches!(d.click("界面缩放"), Some(Action::Settings(_))),
        "UI scale did not emit settings"
    );
    assert_eq!(d.passes, 2);
    assert_eq!(d.menu.settings.scale, UiScale::Percent100);
    assert_eq!(d.cue, Some(Cue::Click));
    d.idle();
    assert!(
        matches!(d.click("全局光照"), Some(Action::Settings(_))),
        "Global illumination did not emit settings"
    );
    assert_eq!(d.menu.settings.preset(), Preset::Custom);
    assert!(!d.menu.settings.quality().gi);
    assert!(
        matches!(d.click("画质"), Some(Action::Settings(_))),
        "Graphics quality did not emit settings"
    );
    assert_eq!(d.menu.settings.preset(), Preset::Low);
    assert!(matches!(d.key(Key::ArrowLeft), Some(Action::Settings(_))));
    assert_eq!(d.menu.settings.preset(), Preset::Custom);
    assert!(!d.menu.settings.quality().gi);
    assert_eq!(d.key(Key::PageDown), None);
    d.idle();
    let nav = &d.menu.navigation;
    assert!(nav.offset > 0.);
    assert!(nav
        .viewport
        .expand(1.)
        .contains_rect(nav.rows[nav.selected].rect));
    let fov = nav
        .rows
        .iter()
        .rev()
        .find(|row| row.label == "视野范围")
        .unwrap()
        .rect;
    assert_eq!(d.click_at(fov.center()), None);
    d.idle();
    d.replace(Event::Text("84".into()));
    assert!(matches!(d.key(Key::Enter), Some(Action::Settings(_))));
    assert_eq!(d.menu.settings.fov(), 84.);
    assert!(
        matches!(d.click("世界静音"), Some(Action::Settings(_))),
        "World mute did not emit settings"
    );
    assert!(d.menu.settings.world_muted);
    assert_eq!(d.cue, Some(Cue::Click));
    let Some(Action::Settings(settings)) = d.click("界面音效") else {
        panic!("settings not submitted")
    };
    assert_eq!(d.cue, None);
    assert!(!settings.ui_sound);
    d.file.values = settings.clone();
    d.menu.saved(d.file.save());
    assert_eq!(d.menu.startup.open_settings().unwrap().values, settings);
    assert_eq!(d.key(Key::PageUp), None);
    d.idle();
    assert!(d.menu.navigation.offset <= 1.);
    assert_eq!(d.key(Key::Escape), None);
    d.idle();
    assert!(
        d.menu.focused_label() == Some("设置"),
        "Expected settings focus"
    );
}

#[test]
fn external_settings_change_leaves_localized_retry_feedback() {
    let mut d = Driver::new();
    d.open("设置");
    let path = d.menu.startup.paths.settings.clone();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[video]\nfov=76").unwrap();
    let Some(Action::Settings(settings)) = d.click("全屏显示") else {
        panic!("Fullscreen toggle did not emit settings");
    };
    d.file.values = settings;
    let error = d.file.save().unwrap_err();
    assert!(error
        .to_string()
        .ends_with("file changed externally, reopen settings"));
    d.menu.saved(Err(error));
    d.idle();
    assert!(
        d.menu
            .save_error
            .as_deref()
            .is_some_and(|text| text.contains("文件已在别处修改，请重新打开设置")
                && !text.contains("Cannot save settings")),
        "Expected localized save feedback"
    );
    assert!(
        d.menu.navigation.rows.iter().any(|r| r.label == "重试保存"),
        "Missing retry action"
    );
    assert_eq!(fs::read_to_string(path).unwrap(), "[video]\nfov=76");
}

#[test]
fn controls_restore_custom_quality_and_retry_save() {
    let mut d = Driver::new();
    d.open("设置");
    for label in ["全屏显示", "阴影", "雨雪粒子", "抗锯齿"] {
        assert!(
            matches!(d.click(label), Some(Action::Settings(_))),
            "Settings toggle did not submit a change"
        );
        d.idle();
    }
    let quality = d.menu.settings.quality();
    assert_eq!(quality.shadow, Shadow::Ultra);
    assert_eq!(quality.particles, Particles::Sparse);
    assert_eq!(quality.antialiasing, Antialiasing::Taa);
    assert!(d.menu.settings.fullscreen);
    assert!(
        matches!(d.click("画质"), Some(Action::Settings(_))),
        "Graphics quality did not emit settings"
    );
    assert!(matches!(d.key(Key::ArrowLeft), Some(Action::Settings(_))));
    assert_eq!(d.menu.settings.quality(), quality);
    d.menu
        .saved(Err(std::io::Error::other("read-only directory")));
    d.idle();
    assert_eq!(d.key(Key::PageDown), None);
    d.idle();
    assert!(
        matches!(d.click("界面动效与受伤提示"), Some(Action::Settings(_))),
        "Motion and injury option did not emit settings"
    );
    assert!(!d.menu.settings.motion);
    for (label, text) in [("鼠标灵敏度", "1.65"), ("世界音量", "39")] {
        let input = d
            .menu
            .navigation
            .rows
            .iter()
            .find(|r| r.label == label && r.text)
            .unwrap()
            .rect;
        assert_eq!(d.click_at(input.center()), None);
        d.idle();
        d.replace(Event::Text(text.into()));
        assert!(matches!(d.key(Key::Enter), Some(Action::Settings(_))));
    }
    assert_eq!(d.menu.settings.sensitivity(), 1.65);
    assert_eq!(d.menu.settings.world_volume(), 39.);
    assert_eq!(
        d.click("重试保存"),
        Some(Action::Settings(d.menu.settings.clone()))
    );
    d.menu.saved(Ok(true));
    d.idle();
    assert!(
        d.menu.navigation.rows.iter().all(|r| r.label != "重试保存"),
        "Save retry remained visible"
    );
}

#[test]
fn small_window_focus_scroll_and_keyboard_activation() {
    let mut d = Driver::new();
    d.pixels = [640, 400];
    d.dpi = 2.;
    d.idle();
    d.idle();
    for expected in ["多人游戏", "设置"] {
        assert_eq!(d.key(Key::ArrowDown), None);
        d.idle();
        assert_eq!(d.menu.focused_label(), Some(expected));
        assert!(d
            .menu
            .navigation
            .viewport
            .expand(1.)
            .contains_rect(d.row(expected)));
    }
    assert_eq!(d.key(Key::Enter), None);
    d.idle();
    assert_eq!(d.menu.panel(), Panel::Settings);
    let count = d.menu.navigation.rows.len();
    for expected in 1..count {
        assert_eq!(d.key(Key::Tab), None);
        d.idle();
        let nav = &d.menu.navigation;
        assert_eq!(nav.selected, expected);
        assert!(
            nav.viewport
                .expand(1.)
                .contains_rect(nav.rows[expected].rect),
            "Selected row {expected} is outside the viewport"
        );
    }
    assert!(
        d.menu.focused_label() == Some("返回"),
        "Expected back button focus"
    );
    d.open("返回");
    d.idle();
    assert!(
        d.menu.focused_label() == Some("设置"),
        "Expected settings focus"
    );
    assert!(
        d.menu
            .navigation
            .viewport
            .expand(1.)
            .contains_rect(d.row("设置")),
        "Settings row outside viewport"
    );
}

#[test]
fn background_precedes_hud_on_every_pass_including_menus() {
    fn check(d: &mut Driver, panel: Panel) {
        let passes = std::cell::Cell::new(0);
        let mut hud = Vec::new();
        let out = d.menu.run_with_background(
            &d.ctx,
            RawInput::default(),
            &d.controller.frame(),
            |ctx| {
                assert_eq!(ctx.current_pass_index(), passes.get());
                passes.set(passes.get() + 1);
                if passes.get() == 1 {
                    ctx.request_discard("Check repeated layout");
                }
            },
            |ui| {
                assert_eq!(passes.get(), ui.ctx().current_pass_index() + 1);
                hud.push(ui.ctx().current_pass_index());
            },
        );
        assert_eq!(d.menu.panel(), panel);
        assert_eq!(passes.get(), 2);
        assert_eq!(out.full.platform_output.num_completed_passes, 2);
        out.full.drop_without_applying_deltas();
        assert!(out.action.is_none());
        if panel == Panel::None {
            assert_eq!(hud, [0, 1]);
        } else {
            assert!(hud.is_empty());
        }
    }

    let mut d = Driver::new();
    check(&mut d, Panel::Home);
    let _ = d.controller.start(&d.menu.startup, Mode::Demo).unwrap();
    d.idle();
    check(&mut d, Panel::None);
    let _ = d.controller.set_ui(d.menu.pause().unwrap());
    d.idle();
    check(&mut d, Panel::Pause);
    d.open("设置");
    check(&mut d, Panel::Settings);
}

#[test]
fn pause_does_not_capture_or_leak_clicks() {
    let mut d = Driver::new();
    let _ = d.controller.start(&d.menu.startup, Mode::Demo).unwrap();
    d.idle();
    assert!(!d.menu.visible());
    let left = input::Event::Button(Button::Left, Edge::Press);
    assert_eq!(
        d.controller.event(left, false),
        controller::Effects::default()
    );
    assert_eq!(d.controller.capture(), Capture::Captured);
    let _ = d
        .controller
        .event(input::Event::Button(Button::Left, Edge::Release), false);
    let escape = input::Event::Key {
        logical: input::Key::Escape,
        physical: input::Key::Escape,
        edge: Edge::Press,
        modifiers: input::Modifiers::default(),
    };
    let intent = d.controller.event(escape, false).intent.unwrap();
    assert_eq!(intent.command, input::Command::Open(Panel::Pause));
    let _ = d.controller.set_ui(d.menu.pause().unwrap());
    assert_eq!(d.controller.capture(), Capture::Free);
    d.idle();
    d.open("设置");
    assert_eq!(d.key(Key::Escape), None);
    d.idle();
    assert!(
        d.menu.focused_label() == Some("设置"),
        "Settings focus was not restored"
    );
    assert_eq!(d.click("继续漫游"), None);
    assert!(d.consumed);
    let _ = d.controller.event(left, d.consumed);
    assert_eq!(d.controller.capture(), Capture::Free);
    d.idle();
    assert!(!d.consumed);
    assert_eq!(
        d.controller.event(left, d.consumed),
        controller::Effects::default()
    );
    assert_eq!(d.controller.capture(), Capture::Captured);
    let _ = d.controller.focus(false);
    d.focused = false;
    assert_eq!(d.controller.capture(), Capture::Free);
    d.idle();
}

#[test]
fn menu_title_bounds() {
    fn check(d: &mut Driver, page: Panel, title: &str) {
        assert_eq!(d.menu.panel(), page);
        let mut bounds = None;
        let action = d.inspect(vec![], |shapes| {
            bounds = shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == title => {
                    Some((t.galley.rect.translate(t.pos.to_vec2()), s.clip_rect))
                }
                _ => None,
            });
        });
        assert_eq!(action, None);
        let (rect, clip) = bounds.unwrap_or_else(|| panic!("Missing title on {page:?}"));
        let top = rect.top() - clip.top();
        assert!(
            clip.contains_rect(rect),
            "Title of {page:?} at {rect:?}, clip {clip:?}, top margin {top}, dpi {}",
            d.dpi
        );
    }

    for system in [true, false] {
        let mut d = Driver::with_fonts(system);
        for (pixels, dpi) in [
            ([1280, 800], 1.25),
            ([1280, 800], 1.5),
            ([800, 500], 1.25),
            ([800, 500], 1.5),
            ([640, 400], 2.),
        ] {
            d.pixels = pixels;
            d.dpi = dpi;
            for scale in [
                UiScale::Auto,
                UiScale::Percent100,
                UiScale::Percent110,
                UiScale::Percent125,
            ] {
                d.menu.settings.scale = scale;
                for (page, title) in [
                    (Panel::SinglePlayer, "单人游戏"),
                    (Panel::Multiplayer, "多人游戏"),
                    (Panel::Settings, "设置"),
                ] {
                    d.menu.change(page);
                    d.idle();
                    d.idle();
                    check(&mut d, page, title);
                    let nav = &d.menu.navigation;
                    let first = nav.rows[0].rect;
                    assert!(
                        first.top() >= nav.viewport.top()
                            && first.bottom() <= nav.viewport.bottom()
                    );
                }
            }
        }
    }

    for (dpi, system) in [(1., true), (1.25, true), (1.25, false)] {
        let mut d = Driver::with_fonts(system);
        d.dpi = dpi;
        d.menu.settings.scale = UiScale::Percent100;
        d.idle();
        d.open("单人游戏");
        check(&mut d, Panel::SinglePlayer, "单人游戏");
        d.open("返回");
        d.open("设置");
        check(&mut d, Panel::Settings, "设置");
        assert_eq!(d.key(Key::Escape), None);
        d.idle();
        let _ = d.controller.start(&d.menu.startup, Mode::Demo).unwrap();
        d.idle();
        let _ = d.controller.set_ui(d.menu.pause().unwrap());
        check(&mut d, Panel::Pause, "离线漫游");
        assert_eq!(d.click("返回主菜单"), Some(Action::Disconnect));
    }
}

#[test]
fn short_single_player_page_keeps_save_note_and_sandbox_button_visible() {
    for custom in [false, true] {
        let mut d = Driver::new();
        d.pixels = [640, 400];
        d.dpi = 2.;
        d.menu.settings.scale = UiScale::Auto;
        let note = if custom {
            "已指定存档路径。已有世界沿用原模式。"
        } else {
            d.menu.startup.paths.save_override = None;
            "两种模式分别存档，进入时自动继续。"
        };
        d.menu.change(Panel::SinglePlayer);
        d.idle();
        d.idle();
        let mut lines = Vec::new();
        let action = d.inspect(vec![], |shapes| {
            for s in shapes {
                if let egui::Shape::Text(t) = &s.shape {
                    if ["单人游戏", note].contains(&t.galley.text()) {
                        lines.push((t.galley.rect.translate(t.pos.to_vec2()), s.clip_rect));
                    }
                }
            }
        });
        assert_eq!(action, None);
        assert_eq!(lines.len(), 2);
        assert!(
            lines.iter().all(|(rect, clip)| clip.contains_rect(*rect)),
            "Clipped menu text {lines:?}"
        );
        assert!(lines[0].0.bottom() <= lines[1].0.top());
        assert!(lines[1].0.bottom() <= d.row("沙盒世界").top());
        let Some(Action::Start(start)) = d.click("沙盒世界") else {
            panic!("Missing sandbox action");
        };
        assert_eq!(start.launch.mode, Mode::Sandbox);
    }
}

#[test]
fn real_layout_across_scales_and_small_high_dpi_viewports() {
    let mut d = Driver::new();
    for (pixels, dpi) in [
        ([1280, 800], 1.),
        ([800, 500], 1.),
        ([800, 500], 1.5),
        ([640, 400], 2.),
    ] {
        d.pixels = pixels;
        d.dpi = dpi;
        for scale in [
            UiScale::Auto,
            UiScale::Percent100,
            UiScale::Percent110,
            UiScale::Percent125,
        ] {
            d.menu.settings.scale = scale;
            for page in [
                Panel::Home,
                Panel::SinglePlayer,
                Panel::Multiplayer,
                Panel::Settings,
            ] {
                d.menu.change(page);
                d.idle();
                d.idle();
                let area = d.menu.navigation.viewport;
                let screen = d.ctx.content_rect();
                assert!(screen.expand(1.).contains_rect(area));
                assert!(!d.menu.navigation.footer.intersects(area));
                assert!(screen.expand(1.).contains_rect(d.menu.navigation.footer));
                if screen.width() >= 800. {
                    assert!(area.right() <= screen.width() * 0.51 + 1.);
                }
                let rows = &d.menu.navigation.rows;
                assert!(
                    rows.iter().all(|r| r.rect.left() >= area.left() - 1.
                        && r.rect.right() <= area.right() + 1.),
                    "{pixels:?} {dpi} {scale:?} {page:?} {area:?}"
                );
                for pair in rows.windows(2) {
                    assert!(!pair[0].rect.shrink(1.).intersects(pair[1].rect.shrink(1.)));
                }
                assert!(area.expand(1.).contains_rect(rows[0].rect));
            }
        }
    }
}

#[test]
fn certificate_diagnostics_are_short_and_do_not_replace_unrelated_reasons() {
    for (reason, expected) in [
        (
            "read server certificate: /private/user/file.der: denied",
            "证书读取失败，请检查路径。",
        ),
        (
            "Connection failed: load server certificate: invalid peer certificate: BadEncoding",
            "请选择有效的 DER 证书。",
        ),
        (
            "the cryptographic handshake failed: error 51: invalid peer certificate: BadSignature",
            "请核对服务器证书后重试。",
        ),
    ] {
        assert!(
            connection_feedback(reason) == expected,
            "Wrong certificate guidance"
        );
    }
    for status in [
        "the cryptographic handshake failed: protocol version",
        "certificate",
        "world save failed",
        "Connection failed: invalid socket address",
        "Disconnected",
    ] {
        assert_eq!(connection_feedback(status), status);
    }
}

#[test]
fn home_shows_certificate_error_and_retry_together() {
    let mut d = Driver::new();
    for (size, dpi) in [([1280, 800], 1.25), ([961, 601], 1.5), ([640, 400], 2.)] {
        d.pixels = size;
        d.dpi = dpi;
        for scale in [
            UiScale::Auto,
            UiScale::Percent100,
            UiScale::Percent110,
            UiScale::Percent125,
        ] {
            d.menu.settings.scale = scale;
            d.menu.change(Panel::Busy);
            let frame = d.controller.frame();
            d.menu.sync(&Frame {
                status: "read server certificate: /long/path/to/missing.der",
                ..frame
            });
            d.menu.navigation.target = Some(1);
            d.idle();
            d.idle();
            let mut warning = None;
            let mut retry = None;
            assert_eq!(
                d.inspect(vec![], |shapes| {
                    for s in shapes {
                        let egui::Shape::Text(t) = &s.shape else {
                            continue;
                        };
                        let bounds = (t.galley.rect.translate(t.pos.to_vec2()), s.clip_rect);
                        match t.galley.text() {
                            "证书读取失败，请检查路径。" => warning = Some(bounds),
                            "多人游戏" => retry = Some(bounds),
                            _ => {}
                        }
                    }
                }),
                None
            );
            let (text, clip) = warning.expect("Missing certificate warning");
            let (retry, button_clip) = retry.expect("Missing retry text");
            assert!(
                clip.contains_rect(text)
                    && text.bottom() <= retry.top()
                    && button_clip.contains_rect(retry),
                "Warning {text:?} or retry {retry:?} clipped at {size:?} {scale:?}"
            );
            assert_eq!(d.click_at(retry.center()), None);
            assert_eq!(d.menu.panel(), Panel::Multiplayer);
        }
    }
}
