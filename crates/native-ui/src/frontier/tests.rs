use super::*;
use crate::{hud, Menu};
use egui::{vec2, Event as Raw, PointerButton, Pos2};
use exa_native_client::{
    input::{Edge, Key, Mode},
    settings::{Settings, Startup},
};
use exa_protocol::vehicle::VehicleAction;
use fixture::Scene;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

mod fixture;
mod online;

struct Driver {
    game: Controller,
    scene: Option<Scene>,
    ctx: Context,
    hud: hud::Hud,
    menu: Menu,
    state: Frontier,
    settings: Settings,
    scale: f32,
    sound: bool,
    time: f64,
}

fn pointer(pos: Pos2, pressed: bool) -> Raw {
    Raw::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

fn tap(game: &mut Controller, key: Key, shift: bool) -> Intent<'static> {
    let event = |edge| input::Event::Key {
        physical: key,
        logical: key,
        edge,
        modifiers: input::Modifiers {
            shift,
            ..Default::default()
        },
    };
    let press = game.event(event(Edge::Press), false);
    assert!(press.dispatch.is_none());
    assert!(game.event(event(Edge::Repeat), false).intent.is_none());
    assert!(game.event(event(Edge::Release), true).intent.is_none());
    press.intent.unwrap()
}

fn directory() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = std::env::var_os("EXA_HOST_TEST_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        PathBuf::from,
    );
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = root.join(format!(
        "m7b-{stamp}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(root).unwrap();
    fs::create_dir(&dir).unwrap();
    eprintln!("isolated V panel directory {dir:?}");
    dir
}

impl Driver {
    fn new(args: &[&str]) -> Self {
        let dir = directory();
        let start = Startup::resolve(args, &dir, Some(&dir), |key| {
            (key == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
        })
        .unwrap();
        let (mut game, file) =
            Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
        let scene = if game.frame().demo {
            let _ = game.set_ui(Frontier::ui());
            Some(Scene::new(&game))
        } else {
            assert!(game.set_identity_path(dir.join("client.uuid")));
            None
        };
        let _ = game.focus(true);
        let ctx = Context::default();
        theme::style(&ctx);
        Self {
            game,
            scene,
            ctx,
            menu: Menu::new(&start, &file.values),
            hud: hud::Hud::default(),
            state: Frontier::default(),
            settings: file.values,
            scale: 1.,
            sound: true,
            time: 0.,
        }
    }

    fn garage() -> Self {
        let mut d = Self::new(&["--demo"]);
        d.scene.as_mut().unwrap().garage(10, 1);
        d.idle();
        d
    }

    fn draw(&mut self, events: Vec<Raw>) -> Output {
        self.render(events, |_| {})
    }

    fn render(&mut self, events: Vec<Raw>, inspect: impl FnOnce(&egui::FullOutput)) -> Output {
        self.time += 1. / 30.;
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1080., 900.) / self.scale);
        let mut raw = RawInput {
            screen_rect: Some(screen),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&raw.viewport_id)
            .unwrap()
            .native_pixels_per_point = Some(self.scale);
        let mut frame = self.game.frame();
        if let Some(scene) = &self.scene {
            scene.apply(&mut frame);
        }
        let mut page = self.state.begin(&frame, &mut raw, self.sound);
        assert!(!raw.events.iter().any(|e| matches!(e, Raw::Key { .. })));
        let view = hud::View::new(&self.game, Screen::Frontier, &self.settings);
        let mut overlay = self.hud.begin(&self.ctx, &frame, &mut raw, view);
        let mut area = Rect::NOTHING;
        let output = self.menu.run_with(&self.ctx, raw, &frame, |ui| {
            area = overlay.show(ui).unwrap();
            assert!(area.top() > screen.top());
            page.show(ui, area);
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("Check repeated layout");
            }
        });
        assert_eq!(output.full.platform_output.num_completed_passes, 2);
        assert!(output.cue.is_none() && output.action.is_none());
        inspect(&output.full);
        output.full.drop_without_applying_deltas();
        let hud = overlay.finish(&self.ctx);
        assert!(!hud.consumed && hud.cue.is_none());
        let out = page.finish(&self.ctx);
        assert!(out.consumed);
        assert_eq!(out.scope, frame.scope);
        for (_, rect) in &self.state.controls.hits {
            assert!(!rect.is_positive() || area.contains_rect(*rect));
        }
        out
    }

    fn idle(&mut self) {
        let out = self.draw(vec![]);
        assert!(out.ui.is_none() && out.cue.is_none() && out.request.is_none());
        assert_eq!(out.error, None);
    }

    fn key(&mut self, key: Key, shift: bool, raw: egui::Key) -> Output {
        let intent = tap(&mut self.game, key, shift);
        assert!(self.state.intent(&intent));
        self.draw(vec![Raw::Key {
            key: raw,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                shift,
                ..Default::default()
            },
        }])
    }

    fn find(&self, predicate: impl Fn(Action) -> bool) -> Control {
        self.state
            .controls
            .hits
            .iter()
            .find_map(|&(key, _)| {
                matches!(key, Control::Press(_, a) if predicate(a)).then_some(key)
            })
            .unwrap()
    }

    fn rect(&self, control: Control) -> Rect {
        self.state
            .controls
            .hits
            .iter()
            .find(|h| h.0 == control)
            .unwrap()
            .1
    }

    fn press(&mut self, key: Control) -> Pos2 {
        let rect = self.rect(key);
        assert!(rect.is_positive(), "{key:?} {rect:?}");
        let pos = rect.center();
        let out = self.draw(vec![Raw::PointerMoved(pos), pointer(pos, true)]);
        assert!(out.cue.is_none() && out.request.is_none());
        pos
    }

    fn click(&mut self, key: Control) -> Output {
        let pos = self.press(key);
        let out = self.draw(vec![pointer(pos, false)]);
        assert_eq!(out.cue, self.sound.then_some(Cue::Click));
        assert_eq!(out.error, None);
        out
    }
}

#[test]
fn vehicle_clicks_keep_displayed_ticket_and_separate_close_from_end() {
    let mut d = Driver::garage();
    for action in [
        Action::Open(Tab::Service),
        Action::Open(Tab::Cargo),
        Action::Vehicle(VehicleAction::Close),
    ] {
        let key = d.find(|a| a == action);
        let out = d.click(key);
        let request = out.request.unwrap();
        assert_eq!(key, Control::Press(request.ticket, request.action()));
        assert_eq!(request.action(), action);
        assert!(out.ui.is_none());
        d.idle();
    }
    let close = d.click(Control::Close);
    assert!(close.request.is_none());
    assert_eq!(close.ui, Some(controller::Ui::default()));
}

#[test]
fn revision_or_target_change_cancels_old_press_but_not_independent_page() {
    let mut d = Driver::garage();
    for (id, revision) in [(10, 2), (11, 1)] {
        let board = d.find(|a| matches!(a, Action::Vehicle(VehicleAction::Board { .. })));
        let point = d.press(board);
        d.scene.as_mut().unwrap().garage(id, revision);
        let out = d.draw(vec![pointer(point, false)]);
        assert!(out.request.is_none() && out.cue.is_none());
        assert_ne!(
            board,
            d.find(|a| matches!(a, Action::Vehicle(VehicleAction::Board { .. })))
        );
    }
    let next = d.find(|a| matches!(a, Action::Next(_)));
    let point = d.press(next);
    d.scene.as_mut().unwrap().garage(11, 2);
    let turn = d.draw(vec![pointer(point, false)]).request.unwrap();
    assert_eq!(next, Control::Press(turn.ticket, turn.action()));
}

#[test]
fn private_offer_and_exclusive_page_have_separate_versions() {
    use exa_protocol::community::Action as Resident;
    let mut d = Driver::new(&["--demo"]);
    d.scene.as_mut().unwrap().talk(21);
    d.scale = 1.3;
    d.idle();
    let trade = d.find(|a| matches!(a, Action::Resident(Resident::Trade { .. })));
    let pos = d.press(trade);
    d.scene.as_mut().unwrap().talk(22);
    let stale = d.draw(vec![pointer(pos, false)]);
    assert!(stale.request.is_none() && stale.cue.is_none());
    let accept = d.find(|a| matches!(a, Action::Resident(Resident::Accept { .. })));
    let choice = d.click(accept).request.unwrap();
    assert_eq!(accept, Control::Press(choice.ticket, choice.action()));
    let next = d.find(|a| matches!(a, Action::Next(_)));
    let turn = d.click(next).request.unwrap();
    let _ = d.key(Key::Tab, false, egui::Key::Tab);
    for _ in 0..15 {
        let _ = d.key(Key::Tab, false, egui::Key::Tab);
    }
    d.idle();
    assert!(d.state.controls.offsets[1] > 0.);
    d.scene.as_mut().unwrap().tail(turn.action());
    d.idle();
    assert_eq!(d.state.controls.offsets[1], 0.);
    assert!(d.state.controls.focus.is_none());
    let hits = &d.state.controls.hits;
    assert_eq!(
        hits.iter()
            .filter(|h| matches!(h.0, Control::Row(_)))
            .count(),
        1
    );
    assert!(!hits.iter().any(|h| h.0 == next));
    let first = d.find(|a| matches!(a, Action::First(_)));
    assert!(d.rect(first).is_positive());
}

#[test]
fn navigation_requires_visible_focus_and_close_wins_over_activation() {
    let mut d = Driver::garage();
    let _ = d.key(Key::Tab, false, egui::Key::Tab);
    assert_eq!(d.state.controls.focus, Some(Control::Close));
    let _ = d.key(Key::Arrow(Direction::Down), false, egui::Key::ArrowDown);
    let board = d.find(|a| matches!(a, Action::Vehicle(VehicleAction::Board { .. })));
    assert_eq!(d.state.controls.focus, Some(board));
    d.scene.as_mut().unwrap().advance();
    d.idle();
    assert_eq!(d.state.controls.focus, Some(board));
    d.sound = false;
    let out = d.key(Key::Space, false, egui::Key::Space);
    assert!(out.cue.is_none());
    let request = out.request.unwrap();
    assert_eq!(board, Control::Press(request.ticket, request.action()));
    let mut old = tap(&mut d.game, Key::Enter, false);
    old.inventory = Some(exa_native_client::inventory::Shortcut::Unavailable);
    assert!(!d.state.intent(&old));
    d.sound = true;
    let mut key = |key| d.state.intent(&tap(&mut d.game, key, false));
    assert!(key(Key::Tab) && key(Key::Enter));
    let out = d.draw(vec![]);
    assert!(out.request.is_none() && out.cue.is_none());
    let enter = tap(&mut d.game, Key::Enter, false);
    assert!(d.state.intent(&enter));
    let close = d.key(Key::V, false, egui::Key::V);
    assert_eq!(close.ui, Some(controller::Ui::default()));
    assert_eq!(close.cue, Some(Cue::Click));
    assert!(close.request.is_none());
    assert!(!d.state.intent(&enter));
}

#[test]
fn confirmation_enters_on_cancel_even_after_keyboard_navigation() {
    use exa_protocol::vehicle::VehicleOperation;
    let mut d = Driver::garage();
    let _ = d.key(Key::Tab, false, egui::Key::Tab);
    let _ = d.key(Key::Tab, false, egui::Key::Tab);
    let cancel = d.find(|a| a == Action::Open(Tab::Service));
    assert_ne!(d.state.controls.focus, Some(cancel));
    // Test confirmation focus only. Retain the actual maintenance return ticket without submitting the fixture.
    let mut frame = d.game.frame();
    d.scene.as_ref().unwrap().apply(&mut frame);
    let mut panel = d.state.model.panel(&frame).unwrap();
    let Subject::Garage(target) = panel.subject else {
        panic!()
    };
    panel.tab = Tab::Confirm(VehicleAction::Operate {
        target,
        inventory_revision: frame.world.inventory.revision,
        operation: VehicleOperation::DiscardFuel {
            expected_millijoules: 87,
        },
    });
    panel
        .actions
        .retain(|b| b.action() == Action::Open(Tab::Service));
    d.state.controls.prepare(&mut RawInput::default(), &panel);
    assert_eq!(d.state.controls.focus, Some(cancel));
    assert!(d.state.controls.top[0]);
}

#[test]
fn held_mouse_blocks_old_keyboard_focus_and_changed_key_cannot_activate() {
    let mut d = Driver::garage();
    let board = d.find(|a| matches!(a, Action::Vehicle(VehicleAction::Board { .. })));
    let _ = d.click(board);
    let cancel = d.press(Control::Close);
    let enter = d.key(Key::Enter, false, egui::Key::Enter);
    assert!(enter.cue.is_none() && enter.request.is_none() && enter.ui.is_none());
    let release = d.draw(vec![pointer(cancel, false)]);
    assert!(release.cue.is_none() && release.request.is_none() && release.ui.is_none());
    assert_eq!(d.state.controls.focus, Some(board));

    d.scene.as_mut().unwrap().garage(10, 2);
    let stale = d.key(Key::Enter, false, egui::Key::Enter);
    assert_eq!(stale.error, Some(CommandError::Stale));
    assert!(stale.cue.is_none() && stale.request.is_none());
    assert!(d.state.controls.focus.is_none());
}

#[test]
fn moving_the_wheel_over_tracking_does_not_scroll_placements() {
    let mut d = Driver::new(&["--demo"]);
    d.scene.as_mut().unwrap().placements();
    d.scale = 2.;
    d.idle();
    let first = d.find(|a| matches!(a, Action::First(_)));
    let pos = d.rect(first).center();
    d.idle();
    let out = d.draw(vec![
        Raw::PointerMoved(pos),
        Raw::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            delta: vec2(0., -96.),
            modifiers: Default::default(),
        },
    ]);
    assert!(out.cue.is_none() && out.request.is_none());
    d.idle();
    assert_eq!(d.state.controls.offsets[0], 0.);
    assert!(d.state.controls.offsets[1] > 0.);
}

#[test]
fn narrow_scaled_lists_scroll_independently_and_keep_reading_focus() {
    let mut d = Driver::new(&["--demo"]);
    d.scene.as_mut().unwrap().placements();
    d.scale = 3.;
    d.idle();
    let last = d.find(|a| {
        matches!(
            a,
            Action::Vehicle(VehicleAction::PlaceFrame { source: 35, .. })
        )
    });
    assert!(!d.rect(last).is_positive());
    let _ = d.key(Key::Tab, true, egui::Key::Tab);
    d.idle();
    let tail = d.state.controls.focus.unwrap();
    assert!(matches!(tail, Control::Row(_)));
    assert!(d.rect(tail).is_positive());
    assert!(d.state.controls.offsets[1] > 0.);
    d.scene.as_mut().unwrap().advance();
    d.idle();
    assert_eq!(d.state.controls.focus, Some(tail));
    assert!(d.key(Key::Enter, false, egui::Key::Enter).request.is_none());
    let _ = d.key(Key::Tab, false, egui::Key::Tab);
    for _ in 0..36 {
        let _ = d.key(Key::Arrow(Direction::Down), false, egui::Key::ArrowDown);
    }
    d.idle();
    assert_eq!(d.state.controls.focus, Some(last));
    assert!(d.state.controls.offsets.iter().all(|&y| y > 0.));
    assert!(d.rect(last).is_positive());
    let out = d.click(last);
    let r = out.request.unwrap();
    assert_eq!(last, Control::Press(r.ticket, r.action()));
}

#[test]
fn blur_and_reopen_invalidate_clicks_and_queued_requests() {
    let mut d = Driver::garage();
    let first = d.find(|a| matches!(a, Action::First(_)));
    let request = d.click(first).request.unwrap();
    let point = d.press(first);
    let _ = d.game.focus(false);
    let mut raw = RawInput {
        focused: false,
        ..Default::default()
    };
    let close = d
        .state
        .begin(&d.game.frame(), &mut raw, true)
        .finish(&d.ctx);
    assert_eq!(close.ui, Some(controller::Ui::default()));
    assert_eq!(close.error, Some(CommandError::Unavailable));
    let _ = d.game.focus(true);
    let _ = d.game.set_ui(Frontier::ui());
    d.idle();
    let out = d.draw(vec![pointer(point, false)]);
    assert!(out.request.is_none() && out.cue.is_none());
    let stale = request.dispatch(&mut d.state, &mut d.game);
    assert_eq!(stale.dispatch, Some(Err(CommandError::Stale)));
}
