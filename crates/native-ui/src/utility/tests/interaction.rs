use super::*;
use crate::{
    hud,
    inspection::{Operation, Output},
    theme, Menu,
};
use egui::{vec2, Context, Rect, Vec2};
use exa_native_client::{
    audio::Cue,
    controller,
    input::{self, Edge, Focus, Key, Panel},
    settings::{Settings, Startup},
};
use exa_protocol::Equipment;
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

struct Driver {
    game: Controller,
    settings: Settings,
    menu: Menu,
    hud: hud::Hud,
    ctx: Context,
    page: Inspection<Action<u32>>,
    device: Equipment,
    size: Vec2,
    time: f64,
}

impl Driver {
    fn new(kind: Kind) -> Self {
        let root = std::env::var_os("EXA_HOST_TEST_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"));
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = root.join(format!("utility-ui-{}-{stamp}", std::process::id()));
        fs::create_dir_all(root).unwrap();
        fs::create_dir(&dir).unwrap();
        let start = Startup::resolve(["--demo"], &dir, Some(&dir), |_| None).unwrap();
        let (mut game, file) = Controller::open(&start, input::Mode::Virtual).unwrap();
        let _ = game.focus(true);
        let ctx = Context::default();
        theme::style(&ctx);
        Self {
            game,
            menu: Menu::new(&start, &file.values),
            settings: file.values,
            hud: hud::Hud::default(),
            ctx,
            page: Inspection::default(),
            device: Equipment {
                id: 5,
                revision: 3,
                kind,
                origin: [0; 3],
                axis: 0,
                pipe_ends: None,
                tank_size: None,
                column_design: None,
                utility: kind.initial_utility(),
                contents: vec![],
                internal_energy_j: 0.,
                enabled: false,
                unit_enabled: false,
                opening: 1.,
                pump_reversed: false,
                thermal: None,
                reading: None,
            },
            size: vec2(1100., 850.),
            time: 0.,
        }
    }

    fn frame(&mut self, rows: Lines, events: Vec<Event>) -> Output<Action<u32>> {
        self.time += 1. / 30.;
        let mut raw = RawInput {
            time: Some(self.time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            focused: true,
            events,
            ..Default::default()
        };
        let frame = self.game.frame();
        self.menu.sync(&frame);
        let target = Target {
            scope: frame.scope,
            id: self.device.id,
            revision: self.device.revision,
        };
        let mut pass = self
            .page
            .begin_fixture(&mut raw, Supplement { target, rows });
        assert!(!raw.events.iter().any(|e| matches!(e, Event::Key { .. })));
        let view = hud::View::new(&self.game, Panel::Inspection, &self.settings);
        let mut hud = self.hud.begin(&self.ctx, &frame, &mut raw, view);
        let mut area = Rect::NOTHING;
        let out = self.menu.run_with(&self.ctx, raw, &frame, |ui| {
            area = hud.show(ui).unwrap();
            pass.show_fixture(ui, area, &self.device);
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("Check repeated layout");
            }
        });
        assert_eq!(out.full.platform_output.num_completed_passes, 2);
        out.full.drop_without_applying_deltas();
        assert!(!hud.finish(&self.ctx).consumed);
        let out = pass.finish(&self.ctx);
        assert!(out.consumed && out.error.is_none());
        assert_eq!(out.scope, target.scope);
        assert!(area.top() > 0.);
        for (_, hit) in self.page.extra_hits() {
            assert!(!hit.is_positive() || area.contains_rect(hit));
        }
        out
    }

    fn key(&mut self, key: Key, raw: egui::Key, rows: Lines) -> Output<Action<u32>> {
        // Roaming has no target equipment. Read-only fixtures reuse production inspection keys.
        let mut keys = input::Input::new(input::Mode::Virtual);
        let _ = keys.sync(input::Context {
            focused: true,
            world: Some(input::World::default()),
            panel: Panel::Inspection,
            focus: Focus::Control,
            ..Default::default()
        });
        let event = |edge| input::Event::Key {
            logical: key,
            physical: key,
            edge,
            modifiers: Default::default(),
        };
        let intent = controller::Intent {
            scope: self.game.frame().scope,
            view: keys.view(),
            command: keys.event(event(Edge::Press), false).command.unwrap(),
            inventory: None,
        };
        assert!(self.page.intent(&intent));
        assert!(keys.event(event(Edge::Release), true).command.is_none());
        self.frame(
            rows,
            vec![Event::Key {
                key: raw,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
        )
    }

    fn pos(&self, action: Click<u32>) -> Pos2 {
        let (_, rect) = self.page.extra_hits().find(|(a, _)| a.0 == action).unwrap();
        assert!(rect.is_positive(), "{action:?} {rect:?}");
        rect.center()
    }
}

fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Default::default(),
        },
    ]
}

fn idle(out: Output<Action<u32>>) {
    assert!(out.request.is_none() && out.cue.is_none());
}

fn chosen(out: Output<Action<u32>>) -> Action<u32> {
    assert_eq!(out.cue, Some(Cue::Click));
    match out.request.unwrap().operation() {
        Operation::Extra(a) => *a,
        _ => panic!("supplemental rows cannot control equipment"),
    }
}

#[test]
fn narrow_keyboard_scroll_and_activate_long_fuel_choice_once() {
    let mut d = Driver::new(Kind::Generator);
    d.size = vec2(320., 380.);
    let mut s = Selection::default();
    let draw = |s: &mut Selection<u32>| {
        let mut rows = Lines::new();
        let mut item = fuel(11);
        item.summary.push_str(&"白桦原木".repeat(20));
        s.fuels(&mut rows, &[item], |_| Some(42));
        rows
    };
    idle(d.frame(draw(&mut s), vec![]));
    idle(d.frame(draw(&mut s), vec![]));
    idle(d.key(Key::PageDown, egui::Key::PageDown, draw(&mut s)));
    for _ in 0..2 {
        idle(d.key(Key::Tab, egui::Key::Tab, draw(&mut s)));
        idle(d.frame(draw(&mut s), vec![]));
    }
    d.pos(Click::Select(11, 42));
    let select = chosen(d.key(Key::Enter, egui::Key::Enter, draw(&mut s)));
    assert_eq!(s.take_action(select), None);
    idle(d.frame(draw(&mut s), vec![]));
    idle(d.key(Key::Tab, egui::Key::Tab, draw(&mut s)));
    idle(d.frame(draw(&mut s), vec![]));
    d.pos(Click::Apply(42));
    let load = chosen(d.key(Key::Enter, egui::Key::Enter, draw(&mut s)));
    assert_eq!(s.take_action(load), Some(42));
    idle(d.frame(draw(&mut s), vec![]));
    let close = d.key(Key::Escape, egui::Key::Escape, draw(&mut s));
    assert_eq!(close.ui, Some(controller::Ui::default()));
    assert!(close.request.is_none());
}

#[test]
fn held_click_cannot_follow_a_replaced_action_or_revision() {
    let mut d = Driver::new(Kind::WaterPurifier);
    let mut s = Selection::default();
    idle(d.frame(batch(&mut s, 100), vec![]));
    idle(d.frame(batch(&mut s, 100), vec![]));
    let pos = d.pos(Click::Apply(101));
    idle(d.frame(batch(&mut s, 100), pointer(pos, true)));
    idle(d.frame(batch(&mut s, 200), pointer(pos, false)));
    idle(d.frame(batch(&mut s, 200), pointer(pos, true)));
    d.device.revision += 1;
    idle(d.frame(batch(&mut s, 200), pointer(pos, false)));
    idle(d.frame(batch(&mut s, 200), vec![]));
    idle(d.frame(batch(&mut s, 200), pointer(pos, true)));
    d.device.id += 1;
    idle(d.frame(batch(&mut s, 200), pointer(pos, false)));
    idle(d.frame(batch(&mut s, 200), vec![]));
    let pos = d.pos(Click::Adjust(Step::More, 201));
    idle(d.frame(batch(&mut s, 200), pointer(pos, true)));
    let increase = chosen(d.frame(batch(&mut s, 200), pointer(pos, false)));
    assert_eq!(s.take_action(increase), None);
    idle(d.frame(batch(&mut s, 200), vec![]));
    d.pos(Click::Apply(202));
}

#[test]
fn lost_focus_rejects_fixture_request_before_the_callback() {
    let mut d = Driver::new(Kind::Tank);
    idle(d.frame(water(), vec![]));
    idle(d.frame(water(), vec![]));
    let pos = d.pos(Click::Apply(22));
    idle(d.frame(water(), pointer(pos, true)));
    let request = d.frame(water(), pointer(pos, false)).request.unwrap();
    let _ = d.game.focus(false);
    assert_eq!(
        request.dispatch_with(&mut d.page, &mut d.game, |_, _| {
            panic!("stale action dispatched after focus loss")
        }),
        Err(CommandError::Stale)
    );
    let mut raw = RawInput {
        focused: false,
        events: pointer(pos, false),
        ..Default::default()
    };
    let mut utility = Utility {
        review_point: Some(pos),
        ..Default::default()
    };
    let extra = utility.supplement(&mut d.game, &mut raw);
    assert!(extra.is_none() && utility.review_point.is_none());
    let out = Inspection::default()
        .begin_with(&d.game, &mut raw, true, true, extra)
        .finish(&d.ctx);
    assert_eq!(out.error, Some(CommandError::Unavailable));
    assert!(out.cue.is_none() && out.request.is_none());
    assert_eq!(d.game.utility_status(), &UtilityStatus::Idle);
}

#[test]
fn drain_requires_a_new_press_and_cancel_is_a_different_action() {
    let mut d = Driver::new(Kind::Tank);
    let review = || {
        let mut rows = Lines::new();
        rows::review(&mut rows, true, Some(20));
        rows
    };
    idle(d.frame(review(), vec![]));
    idle(d.frame(review(), vec![]));
    let pos = d.pos(Click::Apply(20));
    let twice = [true, false, true, false]
        .into_iter()
        .flat_map(|pressed| pointer(pos, pressed))
        .collect();
    idle(d.frame(review(), twice));
    idle(d.frame(review(), pointer(pos, true)));
    assert_eq!(
        chosen(d.frame(review(), pointer(pos, false))).0,
        Click::Apply(20)
    );
    idle(d.frame(water(), vec![]));
    idle(d.frame(water(), vec![]));
    let confirm = d.pos(Click::Apply(22));
    let cancel = d.pos(Click::Apply(21));
    assert_ne!(confirm, cancel);
    // Simulate wrapping that places confirmation at the original click position.
    let mut guard = Utility {
        review_point: Some(confirm),
        ..Default::default()
    };
    for pressed in [true, false] {
        let mut raw = RawInput {
            events: pointer(confirm, pressed),
            ..Default::default()
        };
        guard.guard_repeat(&mut raw);
        idle(d.frame(water(), raw.events));
    }
    idle(d.frame(water(), pointer(cancel, true)));
    assert_eq!(
        chosen(d.frame(water(), pointer(cancel, false))).0,
        Click::Apply(21)
    );
    idle(d.frame(water(), pointer(confirm, true)));
    assert_eq!(
        chosen(d.frame(water(), pointer(confirm, false))).0,
        Click::Apply(22)
    );
}
