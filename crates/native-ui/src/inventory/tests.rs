use super::*;
use crate::{hud, theme, Menu};
use egui::{vec2, Context, Modifiers, Pos2, Rect};
use exa_native_client::{
    input::{self, Edge, Key, Mode},
    settings::Startup,
};
use std::{fs, path::PathBuf};

mod online;

struct Driver {
    #[cfg(feature = "gpu")]
    recording: Option<Box<Recording>>,
    fixture: Option<Box<exa_client::session::Model>>,
    start: Startup,
    ctx: Context,
    state: State,
    hud: hud::Hud,
    game: Controller,
    menu: Menu,
    panel: Panel,
    time: f64,
    pixels: [u32; 2],
    scale: f32,
    sound: bool,
    modifiers: Modifiers,
}

fn directory(online: bool) -> PathBuf {
    crate::host_dir::create("inventory", online)
}

impl Driver {
    fn new(online: bool) -> Self {
        let dir = directory(online);
        let args: &[&str] = if online {
            &["--singleplayer", "--survival"]
        } else {
            &["--demo"]
        };
        let start = Startup::resolve(args.iter().copied(), &dir, Some(&dir), |key| {
            (key == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
        })
        .unwrap();
        Self::launch(start, online.then(|| dir.join("id")))
    }

    fn launch(start: Startup, identity: Option<PathBuf>) -> Self {
        let (mut game, file) =
            Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
        let _ = game.focus(true);
        if let Some(path) = identity {
            assert!(game.set_identity_path(path));
            let _ = game.menu_presented();
            let _ = game.menu_presented();
        }
        let ctx = Context::default();
        theme::style(&ctx);
        Self {
            #[cfg(feature = "gpu")]
            recording: None,
            fixture: None,
            ctx,
            game,
            menu: Menu::new(&start, &file.values),
            start,
            state: State::default(),
            hud: hud::Hud::default(),
            panel: Panel::None,
            time: 0.,
            pixels: [1400, 1040],
            scale: 1.,
            sound: true,
            modifiers: Modifiers::NONE,
        }
    }

    fn send(&mut self, events: Vec<Event>) -> Output {
        self.render(events, |_| {})
    }

    fn render(&mut self, events: Vec<Event>, inspect: impl FnOnce(&egui::FullOutput)) -> Output {
        self.time += 1. / 30.;
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(self.pixels[0] as f32, self.pixels[1] as f32) / self.scale,
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&raw.viewport_id)
            .unwrap()
            .native_pixels_per_point = Some(self.scale);
        let frame = self.game.frame();
        assert!(self.hud.sync(&self.ctx, &frame, true).is_none());
        let mut pass = self
            .state
            .begin(&self.game, self.panel, &mut raw, self.sound);
        if let Some(model) = self.fixture.as_deref() {
            assert!(raw.events.is_empty());
            pass.frame.world = model;
        }
        let settings = exa_native_client::settings::Settings::default();
        let mut view = hud::View::new(&self.game, pass.panel(), &settings);
        if pass.panel() == Panel::None && frame.connected {
            let options = exa_native_client::weather::Options {
                settings: &settings,
                focused: true,
                menu_visible: false,
                gi_ready: false,
            };
            view.weather = exa_native_client::weather::Driver::default()
                .present(&self.game, options, 0., None)
                .map(|p| p.weather);
        }
        let mut hud = self.hud.begin(&self.ctx, &frame, &mut raw, view);
        assert!(!raw.events.iter().any(|e| matches!(e, Event::Key { .. })));
        #[cfg(not(feature = "gpu"))]
        let repeat_layout = true;
        #[cfg(feature = "gpu")]
        let repeat_layout = self.recording.is_none();
        let out = self
            .menu
            .run_with(&self.ctx, raw, &self.game.frame(), |ui| {
                ui.painter().rect_filled(ui.max_rect(), 0, theme::SURFACE);
                if let Some(mut area) = hud.show(ui) {
                    area.min.y = area.min.y.max(76.);
                    pass.show(ui, area, &hud);
                }
                if repeat_layout && ui.ctx().current_pass_index() == 0 {
                    ui.ctx().request_discard("Check repeated layout");
                }
            });
        if repeat_layout {
            assert!(out.full.platform_output.num_completed_passes >= 2);
        }
        inspect(&out.full);
        #[cfg(feature = "gpu")]
        if let Some(recording) = &mut self.recording {
            recording.frame.append(out.full);
        } else {
            out.full.drop_without_applying_deltas();
        }
        #[cfg(not(feature = "gpu"))]
        out.full.drop_without_applying_deltas();
        let h = hud.finish(&self.ctx);
        assert!(h.request.is_none() && h.ui.is_none() && h.cue.is_none());
        pass.finish()
    }

    fn apply(&mut self, out: Output) {
        assert_eq!(out.error, None);
        if let Some(request) = out.request {
            let result = request.dispatch(&mut self.state, &mut self.game);
            assert_eq!(result.dispatch, Some(Ok(())));
        }
        if let Some(ui) = out.ui {
            self.panel = ui.panel;
            let _ = self.game.set_ui(ui);
        }
        if let Some(ui) = sync(&self.game, self.panel) {
            self.panel = ui.panel;
            let _ = self.game.set_ui(ui);
        }
    }

    fn idle(&mut self) {
        let out = self.send(Vec::new());
        assert!(out.request.is_none() && out.cue.is_none());
        self.apply(out);
    }

    fn tap(&mut self, key: Key) -> Output {
        let event = |edge| input::Event::Key {
            physical: key,
            logical: key,
            edge,
            modifiers: input::Modifiers {
                shift: self.modifiers.shift,
                ..Default::default()
            },
        };
        let intent = self.game.event(event(Edge::Press), false).intent.unwrap();
        let _ = self.game.event(event(Edge::Release), true);
        assert!(self.state.intent(self.panel, intent).is_none());
        self.send(vec![Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }])
    }

    fn key(&mut self, key: Key) {
        let out = self.tap(key);
        self.apply(out);
        self.idle();
    }

    fn center(&self, control: Control) -> Pos2 {
        let rect = self
            .state
            .hits
            .iter()
            .find(|(c, _)| *c == control)
            .unwrap()
            .1;
        assert!(rect.is_positive() && rect.top() >= 76., "{rect:?}");
        rect.center()
    }

    fn pointer(&mut self, pos: Pos2, button: PointerButton, pressed: bool) -> Output {
        self.send(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: self.modifiers,
            },
        ])
    }

    fn click(&mut self, control: Control, button: PointerButton) -> Output {
        let pos = self.center(control);
        let down = self.pointer(pos, button, true);
        assert!(down.request.is_none() && down.ui.is_none() && down.cue.is_none());
        self.pointer(pos, button, false)
    }
}

#[test]
fn demo_is_read_only_journal_close_and_no_click_through() {
    let mut d = Driver::new(false);
    d.key(Key::Tab);
    assert_eq!(d.panel, Panel::Inventory);
    assert!(d.game.inventory().is_none());
    let positions: Vec<_> = (0..36)
        .map(|i| d.center(Control::Cell(Slot::Player(i))))
        .collect();
    assert!(positions[9].y < positions[18].y && positions[27].y < positions[0].y);
    assert_eq!(positions[9].x, positions[0].x);
    assert_eq!(positions[35].x, positions[8].x);
    assert_eq!(
        d.state
            .hits
            .iter()
            .filter(|(c, _)| matches!(c, Control::Cell(_)))
            .count(),
        36
    );
    let disabled = d.click(Control::Page(Panel::Craft), PointerButton::Primary);
    assert!(disabled.ui.is_none() && disabled.request.is_none() && disabled.cue.is_none());
    for page in [Panel::Body, Panel::Tasks, Panel::Inventory] {
        let navigation = d.click(Control::Page(page), PointerButton::Primary);
        assert_eq!(navigation.ui.unwrap().panel, page);
        assert!(navigation.request.is_none());
        d.apply(navigation);
        d.idle();
    }
    let journal = d.click(Control::Page(Panel::Journal), PointerButton::Primary);
    assert_eq!(journal.ui.unwrap().panel, Panel::Journal);
    assert!(journal.cue.is_none() && journal.consumed);
    d.sound = false;
    let close = d.click(Control::Page(Panel::None), PointerButton::Primary);
    assert!(close.consumed && close.cue.is_none());
    d.apply(close);
    assert_eq!(d.panel, Panel::None);
    d.idle();
}

#[test]
fn small_scaled_window_and_old_press_after_blur() {
    let mut d = Driver::new(false);
    d.pixels = [720, 520];
    d.scale = 1.5;
    d.key(Key::Tab);
    d.idle();
    let pos = d.center(Control::Page(Panel::Journal));
    let _ = d.pointer(pos, PointerButton::Primary, true);
    assert!(d.state.press.is_some());
    let _ = d.game.focus(false);
    d.state.reset();
    let _ = d.game.focus(true);
    d.idle();
    let out = d.pointer(pos, PointerButton::Primary, false);
    assert!(out.ui.is_none() && out.request.is_none() && out.cue.is_none());
    d.key(Key::Escape);
    assert_eq!(d.panel, Panel::None);
}

#[test]
fn demo_short_pages_keep_all_nine_hotbar_targets_and_remain_read_only() {
    let mut d = Driver::new(false);
    d.pixels = [430, 370];
    d.scale = 1.25;
    d.key(Key::Tab);
    let bar = std::array::from_fn::<_, 9, _>(|i| d.center(Control::Cell(Slot::Player(i as u8))));
    for start in [18, 27, 9] {
        let page = d.click(Control::Browse(Slot::Player(start)), PointerButton::Primary);
        assert!(page.request.is_none() && page.ui.is_none());
        d.apply(page);
        d.idle();
        for i in 0..9 {
            assert_eq!(
                bar[usize::from(i)],
                d.center(Control::Cell(Slot::Player(i)))
            );
            let cell = d.click(
                Control::Cell(Slot::Player(start + i)),
                PointerButton::Primary,
            );
            assert!(cell.request.is_none() && cell.ui.is_none() && cell.cue.is_none());
        }
    }
}

#[test]
fn chest_pages_require_access_and_matching_publication() {
    let mut s = Stamp {
        scope: Scope::default(),
        revision: 3,
        chest: None,
        storage: None,
    };
    assert_eq!(s.page(Panel::Chest), Panel::None);
    s.chest = Some(Chest::Waiting([-1, 4, 0]));
    assert_eq!(s.page(Panel::None), Panel::RequestingChest);
    s.chest = Some(Chest::Open([-1, 4, 0]));
    assert_eq!(s.page(Panel::RequestingChest), Panel::None);
    s.storage = Some(1);
    assert_eq!(s.page(Panel::RequestingChest), Panel::Chest);
    s.chest = None;
    assert_eq!(s.page(Panel::Chest), Panel::None);
}

#[test]
fn exposure_bleeding_and_measurements_keep_units_and_precision() {
    use exa_protocol::{Cold, NeedsView, Shelter, ThermalView, Wound};
    let n = NeedsView {
        thermal: ThermalView {
            temperature: 3412,
            change: -3,
            cold: Cold::Hypothermia,
            shelter: Shelter::Enclosed,
            night: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let text = body::climate(&n);
    for expected in ["34.12", "-0.03", "失温暂停回血", "封闭庇护", "夜间"] {
        assert!(text.contains(expected), "Missing inventory details");
    }
    for part in BodyPart::ALL {
        let text = body::wound(
            part,
            Wound {
                damage: 16,
                bleeding: 3,
                bandaged: false,
            },
        );
        assert!(
            text.contains("流血 3 级") && text.contains("16 / 100"),
            "Wrong wound severity or health"
        );
    }
    assert_eq!(grid::measure(Some(2_597_400), "kg"), "2597.4 kg");
    assert_eq!(grid::measure(Some(1), "L"), "0.001 L");
    assert!(
        grid::measure(None, "L") == "未知",
        "Unknown volume was displayed as measured"
    );
}

#[cfg(feature = "gpu")]
struct Recording {
    probe: crate::painter::Probe,
    frame: egui::FullOutput,
    captures: usize,
}
