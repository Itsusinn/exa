//! Exercise the menu and controller on CPU. Cancel during deferred startup to avoid network and system input.
use super::{world::Request, Status};
use crate::{controls::Controls, keys::Keys};
use exa_client_runtime::{
    input::{Capture, Edge, Event, Key, Mode, Modifiers, Panel},
    settings::{Mode as Launch, Startup, UiScale},
    Controller, Flow,
};
use exa_desktop::Pointer;
use exa_ui::{egui, theme, Action, Output};
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    keyboard::{Key as Logical, ModifiersState, NamedKey},
};

mod quality;

impl Status {
    /// Only CPU tests allow missing glyphs. Keep production themes and controls and fail on other initialization errors.
    pub(crate) fn install_for_layout_test(&mut self) {
        if let Err(error) = self.install() {
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "{error}");
            eprintln!("Checking interaction and layout only, glyphs unverified. {error}");
            theme::style(&self.context);
        }
    }
}

pub(super) struct Forbidden;
impl Pointer for Forbidden {
    fn grab(&self) -> Result<(), String> {
        panic!("Virtual path requested system capture")
    }

    fn restore(&self) -> Result<(), String> {
        panic!("Virtual path requested system release")
    }
}

#[derive(Default)]
pub(super) struct KeyFlags {
    pub shift: bool,
    pub ui_shift: bool,
    pub synthetic: bool,
}

impl Controls {
    // winit KeyEvent has private fields. Feed text services before dispatching each physical edge.
    pub(super) fn panel_key(&mut self, key: Key, flags: KeyFlags) {
        let logical = match key {
            Key::B => Logical::Character("b".into()),
            Key::E => Logical::Character("e".into()),
            Key::J => Logical::Character("j".into()),
            Key::Digit(n) => Logical::Character(n.to_string().into()),
            Key::F6 => Logical::Named(NamedKey::F6),
            Key::Escape => Logical::Named(NamedKey::Escape),
            Key::Tab => Logical::Named(NamedKey::Tab),
            Key::Enter => Logical::Named(NamedKey::Enter),
            Key::PageUp => Logical::Named(NamedKey::PageUp),
            Key::PageDown => Logical::Named(NamedKey::PageDown),
            _ => unreachable!(),
        };
        for edge in [Edge::Press, Edge::Release] {
            self.sync_ui(&Forbidden);
            let ui = &mut self.ui;
            let consumed = ui.consumes();
            if consumed && !flags.synthetic && ui.focused && !ui.blocked {
                if flags.ui_shift {
                    ui.input.modifiers(ModifiersState::SHIFT);
                }
                ui.input.key(
                    &logical,
                    logical.to_text(),
                    edge == Edge::Press,
                    false,
                    ui.editing(),
                    &ui.platform,
                );
                if flags.ui_shift {
                    ui.input.modifiers(ModifiersState::empty());
                }
            }
            self.translated(
                Event::Key {
                    physical: key,
                    logical: key,
                    edge,
                    modifiers: Modifiers {
                        shift: flags.shift,
                        ..Default::default()
                    },
                },
                consumed,
                flags.synthetic,
                &Forbidden,
            );
        }
    }
}

pub(super) struct Driver {
    start: Startup,
    pub(super) controls: Controls,
    keys: Keys,
}

impl Driver {
    pub(super) fn new(args: &[&str]) -> Self {
        Self::at(args, Self::root())
    }

    fn root() -> std::path::PathBuf {
        static ID: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!(
                "m5c-ui-{}-{stamp}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir(&root).unwrap();
        root
    }

    pub(super) fn at(args: &[&str], root: std::path::PathBuf) -> Self {
        let start = Startup::resolve(args, &root, Some(&root), |key| {
            let path = match key {
                "EXA_SAVE_PATH" => "isolated.bin",
                "EXA_SETTINGS_PATH" => "preferences.cfg",
                _ => return None,
            };
            Some(root.join(path).into_os_string())
        })
        .unwrap();
        fs::write(&start.paths.settings, "").unwrap();
        Self::open(start, &root)
    }

    fn open(start: Startup, root: &Path) -> Self {
        let (mut game, settings) =
            Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
        if start.launch.mode != Launch::Demo {
            assert!(game.set_identity_path(root.join("identity")));
        }
        let mut status = Status::new(&start, settings, Mode::Virtual);
        status.install_for_layout_test();
        let mut controls = Controls::new(game, Mode::Virtual, status);
        controls.focus(true, &Forbidden);
        let mut driver = Self {
            start,
            controls,
            keys: Keys::default(),
        };
        driver.idle();
        driver
    }

    pub(super) fn layout_with_request(&mut self) -> (Output, Option<Request>) {
        let c = &mut self.controls;
        let (mut out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
        // CPU checks discard texture updates explicitly. Layout alone does not count as presentation.
        out.full.textures_delta.clear();
        (out, request)
    }

    pub(super) fn layout(&mut self) -> Output {
        let (out, request) = self.layout_with_request();
        assert!(request.is_none());
        out
    }

    pub(super) fn finish(&mut self, out: Output) -> bool {
        self.controls.finish_ui(out, false, None, &Forbidden)
    }

    pub(super) fn idle(&mut self) {
        let out = self.layout();
        assert_eq!(out.action, None);
        assert!(!self.finish(out));
    }

    pub(super) fn stroke(&mut self, key: Logical, text: Option<&str>, mods: ModifiersState) {
        let ui = &mut self.controls.ui;
        let editing = ui.editing();
        ui.input.modifiers(mods);
        for pressed in [true, false] {
            ui.input
                .key(&key, text, pressed, false, editing, &ui.platform);
        }
        ui.input.modifiers(ModifiersState::empty());
    }

    fn layout_key(&mut self, key: NamedKey) -> Output {
        self.stroke(Logical::Named(key), None, ModifiersState::empty());
        self.layout()
    }

    pub(super) fn key(&mut self, key: NamedKey) {
        let out = self.layout_key(key);
        assert!(!self.finish(out));
    }

    pub(super) fn window(&mut self, event: WindowEvent) {
        self.controls.route(&event, &mut self.keys, 1., &Forbidden);
    }

    pub(super) fn click(&mut self) {
        for state in [ElementState::Pressed, ElementState::Released] {
            self.window(WindowEvent::MouseInput {
                device_id: DeviceId::dummy(),
                state,
                button: MouseButton::Left,
            });
        }
    }

    pub(super) fn assert_delayed_capture(&mut self) {
        self.click();
        assert_eq!(self.controls.game.capture(), Capture::Free);
        self.idle();
        self.click();
        assert_eq!(self.controls.game.capture(), Capture::Captured);
    }

    fn open_multiplayer(&mut self) {
        self.key(NamedKey::ArrowDown);
        self.key(NamedKey::Enter);
        self.idle();
    }

    fn open_pause(&mut self) {
        for edge in [Edge::Press, Edge::Release] {
            self.controls.send(
                Event::Key {
                    logical: Key::Escape,
                    physical: Key::Escape,
                    edge,
                    modifiers: Default::default(),
                },
                false,
                &Forbidden,
            );
        }
        assert_eq!(self.controls.ui.menu.panel(), Panel::Pause);
        self.idle();
    }
}

#[test]
fn menu_click_reaches_virtual_pcm_and_blur_discards_the_tail() {
    use crate::sound::tests::audible;
    let mut d = Driver::new(&[]);
    let c = &mut d.controls;
    c.ui.environment(&c.game, 0.1, false);
    assert!(!audible(&mut c.ui.sound));
    d.key(NamedKey::Enter);
    let c = &mut d.controls;
    assert_eq!(c.ui.menu.panel(), Panel::SinglePlayer);
    c.ui.environment(&c.game, 0.1, false);
    assert!(audible(&mut c.ui.sound));
    c.focus(false, &Forbidden);
    assert!(!audible(&mut c.ui.sound));
    c.focus(true, &Forbidden);
    c.ui.environment(&c.game, 0.1, false);
    assert!(!audible(&mut c.ui.sound));
}

#[test]
fn settings_retry_keeps_live_value_and_respects_external_changes() {
    let mut d = Driver::new(&[]);
    d.key(NamedKey::ArrowDown);
    d.key(NamedKey::ArrowDown);
    d.key(NamedKey::Enter);
    d.idle();
    assert!(
        d.controls.ui.menu.focused_label() == Some("界面缩放"),
        "Expected scale control focus"
    );
    d.controls.ui.context.on_end_pass(
        "Multi-pass layout",
        std::sync::Arc::new(|ui| {
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("Relayout");
            }
        }),
    );
    fs::write(&d.start.paths.settings, "# external").unwrap();
    let out = d.layout_key(NamedKey::ArrowRight);
    assert_eq!(out.full.platform_output.num_completed_passes, 2);
    assert!(matches!(out.action, Some(Action::Settings(_))));
    d.finish(out);
    assert_eq!(d.controls.ui.file.values.scale, UiScale::Percent100);
    assert_eq!(fs::read(&d.start.paths.settings).unwrap(), b"# external");
    fs::write(&d.start.paths.settings, "").unwrap();
    d.idle();
    for _ in 0..32 {
        if d.controls.ui.menu.focused_label() == Some("重试保存") {
            break;
        }
        d.key(NamedKey::Tab);
    }
    assert!(
        d.controls.ui.menu.focused_label() == Some("重试保存"),
        "Expected save retry focus"
    );
    d.key(NamedKey::Enter);
    assert_eq!(
        d.start.open_settings().unwrap().values,
        d.controls.ui.file.values
    );
}

#[test]
fn virtual_ime_and_clipboard_edit_the_real_multiplayer_fields_once() {
    let mut d = Driver::new(&[]);
    d.open_multiplayer();
    assert!(d.controls.ui.editing());
    d.key(NamedKey::Tab);
    assert!(
        d.controls.ui.menu.focused_label() == Some("玩家名称"),
        "Expected player name focus"
    );
    let ctrl = ModifiersState::CONTROL;
    let plain = ModifiersState::empty();
    d.stroke(Logical::Character("a".into()), None, ctrl);
    d.window(WindowEvent::Ime(Ime::Preedit("lin".into(), Some((3, 3)))));
    d.stroke(Logical::Character("n".into()), Some("n"), plain);
    d.window(WindowEvent::Ime(Ime::Commit("林".into())));
    d.stroke(Logical::Character("林".into()), Some("林"), plain);
    d.idle();
    d.stroke(Logical::Character("a".into()), None, ctrl);
    d.stroke(Logical::Character("c".into()), None, ctrl);
    d.idle();
    assert!(
        d.controls.ui.platform.paste().as_deref() == Some("林"),
        "Clipboard text changed"
    );
    d.stroke(Logical::Character("v".into()), None, ctrl);
    d.idle();
    d.key(NamedKey::End);
    d.window(WindowEvent::Ime(Ime::Preedit(
        "未提交".into(),
        Some((3, 6)),
    )));
    d.idle();
    d.controls.focus(false, &Forbidden);
    d.idle();
    d.controls.focus(true, &Forbidden);
    d.idle();
    assert!(d.controls.ui.editing());
    d.key(NamedKey::Tab);
    d.key(NamedKey::Tab);
    assert!(!d.controls.ui.editing());
    let out = d.layout_key(NamedKey::Enter);
    let Some(Action::Start(start)) = &out.action else {
        panic!("Expected multiplayer launch parameters")
    };
    assert_eq!(start.launch.mode, Launch::Multiplayer);
    assert!(start.launch.name == "林", "Launch name changed");
    assert_eq!(start.launch.certificate, d.start.launch.certificate);
    d.finish(out);
    assert_eq!(d.controls.game.frame().flow, Flow::Entering);
    d.key(NamedKey::Escape);
    assert_eq!(d.controls.game.frame().flow, Flow::Home);
}

#[test]
fn singleplayer_modes_use_isolated_paths_and_exit_is_final() {
    let mut d = Driver::new(&[]);
    for mode in [Launch::Sandbox, Launch::Survival] {
        d.key(NamedKey::Enter);
        d.idle();
        if mode == Launch::Survival {
            d.key(NamedKey::ArrowDown);
        }
        let out = d.layout_key(NamedKey::Enter);
        let Some(Action::Start(start)) = &out.action else {
            panic!("Expected selected single-player world")
        };
        assert_eq!(start.launch.mode, mode);
        assert_eq!(start.paths, d.start.paths);
        assert!(start.paths.save_override.is_some());
        d.finish(out);
        assert_eq!(d.controls.game.frame().flow, Flow::Entering);
        d.key(NamedKey::Escape);
        d.idle();
        assert_eq!(d.controls.game.frame().flow, Flow::Home);
    }
    d.key(NamedKey::ArrowUp);
    assert!(
        d.controls.ui.menu.focused_label() == Some("退出游戏"),
        "Expected exit focus"
    );
    let out = d.layout_key(NamedKey::Enter);
    assert!(d.finish(out));
    assert_eq!(d.controls.game.frame().flow, Flow::Exited);
}

#[test]
fn second_frame_cancel_precedes_deferred_launch() {
    let mut d = Driver::new(&["--singleplayer", "--survival"]);
    for _ in 0..4 {
        d.idle();
    }
    let out = d.layout();
    assert!(out.consumed && !out.full.shapes.is_empty());
    d.controls.finish_ui(out, true, None, &Forbidden);
    assert_eq!(d.controls.game.frame().flow, Flow::Entering);
    let out = d.layout_key(NamedKey::Escape);
    assert_eq!(out.action, Some(Action::Disconnect));
    d.controls.finish_ui(out, true, None, &Forbidden);
    let frame = d.controls.game.frame();
    assert_eq!(frame.flow, Flow::Home);
    assert!(!frame.local_running && !frame.connected && !frame.shutdown_pending);
}

#[test]
fn empty_certificate_stays_on_the_form_with_a_visible_error() {
    let mut d = Driver::new(&[]);
    d.open_multiplayer();
    d.key(NamedKey::Tab);
    d.key(NamedKey::Tab);
    d.stroke(
        Logical::Character("a".into()),
        None,
        ModifiersState::CONTROL,
    );
    d.key(NamedKey::Backspace);
    d.key(NamedKey::Tab);
    d.key(NamedKey::Enter);
    let out = d.layout();
    assert!(
        out.full.shapes.iter().any(|shape| matches!(
            &shape.shape,
            egui::Shape::Text(text) if text.galley.text().contains("请指定服务器证书")
        )),
        "Missing certificate prompt"
    );
    assert_eq!(d.controls.game.frame().flow, Flow::Home);
    assert_eq!(d.controls.ui.menu.panel(), Panel::Multiplayer);
    assert!(d.controls.ui.editing());
    d.finish(out);
}

#[test]
fn pause_rebinding_updates_controller_and_survives_restart() {
    let mut d = Driver::new(&["--demo"]);
    d.open_pause();
    d.key(NamedKey::ArrowDown);
    d.key(NamedKey::ArrowDown);
    d.key(NamedKey::Enter);
    d.idle();
    assert_eq!(d.controls.ui.menu.focused_label(), Some("前进"));
    d.key(NamedKey::Enter);
    d.stroke(
        Logical::Character("q".into()),
        Some("q"),
        ModifiersState::empty(),
    );
    let out = d.layout();
    assert!(matches!(out.action, Some(Action::Settings(_))));
    assert!(!d.finish(out));
    assert_eq!(d.controls.game.bindings().key(Key::W), Key::Q);
    assert_eq!(d.controls.game.capture(), Capture::Free);
    let (reopened, _) = Controller::open(&d.start, Mode::Virtual).unwrap();
    assert_eq!(reopened.bindings(), d.controls.game.bindings());
}

#[test]
fn pause_and_refocus_consume_the_whole_batch_and_never_call_the_pointer() {
    let mut d = Driver::new(&["--demo"]);
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Captured);
    d.open_pause();
    assert_eq!(d.controls.game.capture(), Capture::Free);
    d.key(NamedKey::Enter);
    assert_eq!(d.controls.ui.menu.panel(), Panel::None);
    d.assert_delayed_capture();
    d.controls.focus(false, &Forbidden);
    d.controls.focus(true, &Forbidden);
    d.assert_delayed_capture();
    d.open_pause();
    d.key(NamedKey::ArrowDown);
    d.key(NamedKey::ArrowDown);
    assert_eq!(d.controls.ui.menu.focused_label(), Some("按键绑定"));
    d.key(NamedKey::Enter);
    assert_eq!(d.controls.ui.menu.panel(), Panel::Bindings);
    d.idle();
    d.key(NamedKey::Escape);
    d.idle();
    d.key(NamedKey::ArrowDown);
    assert_eq!(d.controls.ui.menu.focused_label(), Some("返回主菜单"));
    d.key(NamedKey::Enter);
    assert_eq!(d.controls.game.frame().flow, Flow::Home);
}

#[test]
fn dpi_conversion_uses_the_frame_size_and_drops_stale_input_on_blur() {
    let mut d = Driver::new(&[]);
    d.window(WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(420., 260.),
    });
    d.click();
    d.window(WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -80.)),
        phase: TouchPhase::Moved,
    });
    let raw = d.controls.ui.input.take([2560, 1600], 2., true, 0.);
    assert_eq!(raw.screen_rect.unwrap().size(), egui::vec2(1280., 800.));
    assert!(raw.events.iter().any(|event| matches!(
        event,
        egui::Event::PointerButton { pos, pressed: true, .. } if *pos == egui::pos2(210., 130.)
    )));
    assert!(raw.events.iter().any(|event| matches!(
        event,
        egui::Event::MouseWheel { delta, .. } if *delta == egui::vec2(0., -40.)
    )));
    d.stroke(
        Logical::Named(NamedKey::Enter),
        None,
        ModifiersState::empty(),
    );
    d.controls.focus(false, &Forbidden);
    d.controls.focus(true, &Forbidden);
    d.idle();
    assert_eq!(d.controls.ui.menu.panel(), Panel::Home);

    #[cfg(feature = "mcp")]
    {
        use super::UiAction::{Click, Inspect, Text};
        let c = &mut d.controls;
        let root = d.start.paths.settings.parent().unwrap();
        c.ui.enable_automation(root);
        let size = [2560, 1600];
        let (mut out, _) = c.ui.layout(&mut c.game, size, 2.);
        out.full.textures_delta.clear();
        assert!(c.ui.virtual_ui(&c.game, size, 2., Inspect).is_err());
        c.finish_ui(out, false, None, &Forbidden);
        assert!(c.ui.virtual_ui(&c.game, size, 1., Inspect).is_err());
        let view = c.ui.virtual_ui(&c.game, size, 2., Inspect).unwrap();
        let row = view["targets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["text"] == "多人游戏")
            .unwrap();
        let point = egui::pos2(
            row["x"].as_f64().unwrap() as f32,
            row["y"].as_f64().unwrap() as f32,
        );
        c.ui.virtual_ui(&c.game, size, 2., Click(point)).unwrap();
        assert!(c.ui.virtual_ui(&c.game, size, 2., Click(point)).is_err());
        c.focus(false, &Forbidden);
        c.focus(true, &Forbidden);
        assert_eq!(
            c.ui.automation.as_ref().unwrap().root.as_deref(),
            Some(root)
        );
        assert!(c.ui.virtual_ui(&c.game, size, 2., Inspect).is_err());
        let (mut out, _) = c.ui.layout(&mut c.game, size, 2.);
        out.full.textures_delta.clear();
        c.finish_ui(out, false, None, &Forbidden);
        assert_eq!(c.ui.menu.panel(), Panel::Home);
        c.ui.virtual_ui(&c.game, size, 2., Click(point)).unwrap();
        let (mut out, _) = c.ui.layout(&mut c.game, size, 2.);
        out.full.textures_delta.clear();
        c.finish_ui(out, false, None, &Forbidden);
        assert_eq!(c.ui.menu.panel(), Panel::Multiplayer);
        assert!(c.ui.virtual_ui(&c.game, size, 2., Inspect).is_err());
        d.idle();
        d.idle();
        let c = &mut d.controls;
        c.ui.virtual_ui(&c.game, [1280, 800], 1., Text("林".into()))
            .unwrap();
        d.idle();
        let c = &mut d.controls;
        let view = c.ui.virtual_ui(&c.game, [1280, 800], 1., Inspect).unwrap();
        assert!(view["targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["text"].as_str().unwrap().contains('林')));
    }
}

#[test]
fn clipboard_requires_focus_editing_and_an_explicit_shortcut() {
    let mut d = Driver::new(&[]);
    // Emulate a regular platform. Backend calls fail immediately in test builds.
    d.controls.ui.platform = super::platform::Platform::new(Mode::Native);
    let try_clipboard = |driver: &mut Driver| {
        for key in ["c", "x", "v"] {
            driver.stroke(
                Logical::Character(key.into()),
                None,
                ModifiersState::CONTROL,
            );
        }
        assert!(!driver.controls.ui.input.take_copy());
        driver.idle();
    };
    assert!(!d.controls.ui.editing());
    try_clipboard(&mut d);
    d.open_multiplayer();
    assert!(d.controls.ui.editing());
    let mut out = d.layout();
    out.full
        .platform_output
        .commands
        .push(egui::OutputCommand::CopyText("未请求".into()));
    d.finish(out);
    d.controls.focus(false, &Forbidden);
    assert!(!d.controls.ui.editing());
    try_clipboard(&mut d);
}

#[test]
fn physical_pointer_hits_the_rendered_button_at_high_dpi() {
    let mut d = Driver::new(&[]);
    let draw = |c: &mut Controls| {
        let mut out = c.ui.run(&c.game.frame(), [2560, 1600], 2.);
        assert_eq!(out.full.pixels_per_point, 2.);
        out.full.textures_delta.clear();
        out
    };
    let out = draw(&mut d.controls);
    let center = out
        .full
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == "多人游戏" => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
        .unwrap();
    d.finish(out);
    d.window(WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(f64::from(center.x * 2.), f64::from(center.y * 2.)),
    });
    for state in [ElementState::Pressed, ElementState::Released] {
        d.window(WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button: MouseButton::Left,
        });
        let out = draw(&mut d.controls);
        d.finish(out);
    }
    assert_eq!(d.controls.ui.menu.panel(), Panel::Multiplayer);
    assert_eq!(d.controls.game.capture(), Capture::Free);
}
