use super::{controls::Section, *};
use crate::{hud, Menu};
use egui::{vec2, Event, Key, PointerButton, Pos2};
use exa_native_client::{
    input::{Edge, Mode},
    settings::{Settings, Startup},
};
use exa_protocol::{DistillationResult, DistillationStage};
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

mod online;
mod scales;

fn directory() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    fs::create_dir_all(&target).unwrap();
    let root = std::env::var_os("EXA_HOST_TEST_DIR").map_or_else(|| target.clone(), PathBuf::from);
    fs::create_dir_all(&root).unwrap();
    assert!(root
        .canonicalize()
        .unwrap()
        .starts_with(target.canonicalize().unwrap()));
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = root.join(format!(
        "m8e4-{}-{stamp}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&path).unwrap();
    eprintln!("isolated designer directory {path:?}");
    path
}

fn pointer(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

fn key(key: Key, modifiers: egui::Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn replace(text: &str) -> Vec<Event> {
    vec![
        key(
            Key::A,
            egui::Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            },
        ),
        Event::Text(text.into()),
    ]
}

fn report(phase: Phase, result: Option<&DistillationResult>) -> Report<'_> {
    Report {
        phase,
        result,
        request_id: Some(5),
        message: "bubble temperature",
        local: "",
        outdated: false,
    }
}

fn sample(n: u8) -> DistillationResult {
    let mut spec = ColumnDesign::default().spec;
    spec.trays = n;
    spec.feed_tray = n;
    DistillationResult {
        spec,
        stages: (1..=n + 1)
            .map(|number| DistillationStage {
                number,
                temperature_k: 310.,
                liquid_butane_fraction: 0.,
                vapor_butane_fraction: 1.,
                liquid_mol_s: 1.25,
                vapor_mol_s: 1.5,
            })
            .collect(),
        distillate_mol_s: 0.5,
        bottoms_mol_s: 0.5,
        distillate_butane_fraction: 0.8,
        bottoms_butane_fraction: 0.2,
        condenser_temperature_k: 308.,
        condenser_duty_w: 50.,
        reboiler_duty_w: 51.,
        max_component_residual_mol_s: 1e-12,
        max_energy_residual_w: 1e-8,
        max_equilibrium_residual: 1e-13,
        iterations: 8,
    }
}

#[test]
fn pressure_precision_linked_feed_and_incomplete_input() {
    let mut base = ColumnDesign::default();
    base.spec.pressure_pa = 512_005.123456789;
    base.spec.feed_mol_s = 0.1234567890123456;
    let mut fields = Fields::from(&base);
    assert_eq!(fields.read(&base), Some(base.clone()));
    fields.0[8] = "6".into();
    assert_eq!(fields.read(&base).unwrap().spec, base.spec);
    fields.0[2] = "525.025".into();
    fields.0[0] = "2".into();
    fields.link_feed();
    let d = fields.read(&base).unwrap();
    assert_eq!(d.spec.pressure_pa, 525_025.);
    assert_eq!(d.spec.feed_tray, 2);
    assert_eq!(d.size(), [6, 4, 6]);
    assert!(fields.step(1, true, &base).is_none());
    for i in 0..9 {
        for bad in ["", ".", "1.", "NaN", "1e", "-1"] {
            let mut edit = fields.clone();
            edit.0[i] = bad.into();
            assert!(edit.read(&base).is_none(), "{i} {bad}");
        }
    }
}

#[test]
fn only_publish_complete_reports_and_distinguish_kettle() {
    assert_eq!(profile::temperature(310., 310., 310.), 0.5);
    assert_eq!(profile::temperature(320., 310., 320.), 1.);
    for n in [2, 12] {
        let mut data = sample(n);
        assert!(
            profile::stage_name(&data.spec, n) == format!("进料 {n}"),
            "Wrong feed stage name"
        );
        assert!(
            profile::stage_name(&data.spec, n + 1) == "再沸器",
            "Wrong reboiler label"
        );
        for phase in [
            Phase::Ready,
            Phase::Queued,
            Phase::Running,
            Phase::WaitingForCancel,
            Phase::Cancelled,
            Phase::Rejected,
            Phase::Failed,
            Phase::Completed,
        ] {
            let view = report(phase, Some(&data));
            assert_eq!(
                profile::published(&view).is_some(),
                phase == Phase::Completed
            );
            assert_eq!(view.explanation().is_some(), phase == Phase::Failed);
        }
        data.stages.pop();
        assert!(profile::published(&report(Phase::Completed, Some(&data))).is_none());
    }
}

// CPU layout only. A designer without Controller cannot produce a dispatchable Action.
struct Layout {
    ctx: Context,
    page: Designer,
    paths: Paths,
    stamp: Stamp,
    draft: ColumnDesign,
    screen: Rect,
    ratio: f32,
    shapes: Vec<egui::epaint::ClippedShape>,
}

impl Layout {
    fn new() -> Self {
        let ctx = Context::default();
        theme::style(&ctx);
        let dir = directory();
        let paths = Startup::resolve(["--demo"], &dir, Some(&dir), |_| None)
            .unwrap()
            .paths;
        Self {
            ctx,
            paths,
            page: Designer::default(),
            stamp: Stamp {
                scope: Scope::default(),
                revision: Scope::default(),
            },
            draft: ColumnDesign::default(),
            ratio: 1.,
            shapes: Vec::new(),
            screen: Rect::from_min_size(Pos2::ZERO, vec2(1100., 850.)),
        }
    }

    fn draw(&mut self, events: Vec<Event>, view: &Report<'_>) -> Option<Button> {
        let mut raw = RawInput {
            screen_rect: Some(self.screen),
            events,
            focused: true,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&raw.viewport_id)
            .unwrap()
            .native_pixels_per_point = Some(self.ratio);
        assert!(self
            .page
            .prepare(&mut raw, &self.paths, self.stamp, &self.draft));
        assert!(!raw.events.iter().any(|e| matches!(
            e,
            Event::Key {
                key: Key::F6 | Key::PageDown | Key::Escape,
                ..
            }
        )));
        let mut draw = None;
        let mut area = self.screen;
        area.min.y += 64.;
        let mut full = self.ctx.run_ui(raw, |ui| {
            let available = Available {
                calculate: !view.pending() && view.phase != Phase::WaitingForCancel,
                cancel: view.pending(),
                apply: true,
            };
            draw = self
                .page
                .draw(ui, area, &self.draft, view, available, draw.take());
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("Check repeated layout");
            }
        });
        assert!((full.pixels_per_point - self.ratio).abs() < 0.001);
        self.shapes = std::mem::take(&mut full.shapes);
        let passes = full.platform_output.num_completed_passes;
        full.drop_without_applying_deltas();
        assert_eq!(passes, 2);
        let clicked = self.page.controls.finish(draw.unwrap());
        for (_, rect) in &self.page.controls.hits {
            assert!(!rect.is_positive() || area.contains_rect(*rect));
        }
        clicked
    }

    fn pos(&self, b: Button) -> Pos2 {
        hit(&self.page, b).center()
    }
}

fn hit(page: &Designer, b: Button) -> Rect {
    page.controls
        .hits
        .iter()
        .find(|h| h.0 == b && h.1.is_positive())
        .unwrap_or_else(|| panic!("invisible {b:?}, scroll offset {}", page.controls.offset))
        .1
}

#[test]
fn pending_cancel_and_failed_reports_do_not_leave_clickable_curves() {
    let mut d = Layout::new();
    let data = sample(6);
    d.draw(vec![], &report(Phase::Completed, Some(&data)));
    let has = |page: &Designer, button| page.controls.hits.iter().any(|h| h.0 == button);
    assert!(has(&d.page, Button::Stage(0, Section::Profile)));
    for (phase, calculate, cancel) in [
        (Phase::Queued, false, true),
        (Phase::Running, false, true),
        (Phase::WaitingForCancel, false, false),
        (Phase::Cancelled, true, false),
        (Phase::Rejected, true, false),
        (Phase::Failed, true, false),
    ] {
        assert_eq!(d.draw(vec![], &report(phase, None)), None);
        assert_eq!(has(&d.page, Button::Calculate), calculate);
        assert_eq!(has(&d.page, Button::Cancel), cancel);
        assert!(has(&d.page, Button::Apply));
        assert!(!has(&d.page, Button::Jump(Section::Table)));
        assert!(!d
            .page
            .controls
            .hits
            .iter()
            .any(|h| matches!(h.0, Button::Stage(..))));
    }
}

#[test]
fn real_text_edit_cycle_scroll_and_invalid_save() {
    let mut d = Layout::new();
    let r = report(Phase::Ready, None);
    d.draw(vec![], &r);
    for (backwards, i) in [(false, 0), (false, 1), (true, 0)] {
        assert!(d.page.controls.intent(input::Command::Cycle { backwards }));
        d.draw(vec![key(Key::F6, egui::Modifiers::default())], &r);
        assert_eq!(d.page.controls.focus, Some(Button::Field(i)));
    }
    d.draw(replace("2"), &r);
    let fields = d.page.fields.as_ref().unwrap();
    assert_eq!(fields.0[0], "2");
    assert_eq!(fields.0[1], "2");
    // Continue editing the accepted two-tray design. Test dropped-frame recovery separately.
    d.draft = fields.read(&d.draft).unwrap();
    d.draw(replace("0"), &r);
    assert!(d.page.controls.hits.iter().all(|h| !matches!(
        h.0,
        Button::Save | Button::Import | Button::Apply | Button::Calculate
    )));
    d.screen.set_width(264.);
    d.screen.set_height(328.);
    d.draw(vec![], &r);
    assert!(d
        .page
        .controls
        .intent(input::Command::Page { backwards: false }));
    d.draw(vec![key(Key::PageDown, egui::Modifiers::default())], &r);
    assert!(d.page.controls.offset > 0.);
    assert!(d
        .page
        .controls
        .intent(input::Command::Page { backwards: true }));
    d.draw(vec![], &r);
    assert_eq!(d.page.controls.offset, 0.);
    assert!(d.page.controls.intent(input::Command::Close(Panel::Design)));
    assert_eq!(
        d.draw(vec![key(Key::Escape, egui::Modifiers::default())], &r),
        Some(Button::Leave(Panel::None))
    );
}

#[test]
fn dropped_valid_input_recovers_but_incomplete_text_stays() {
    let mut d = Layout::new();
    let r = report(Phase::Ready, None);
    d.draw(vec![], &r);
    assert!(d
        .page
        .controls
        .intent(input::Command::Cycle { backwards: false }));
    d.draw(vec![], &r);
    d.draw(replace("-"), &r);
    d.page.discard_unpresented();
    d.draw(vec![], &r);
    assert_eq!(d.page.fields.as_ref().unwrap().0[0], "-");
    d.draw(replace("9"), &r);
    assert_eq!(d.page.fields.as_ref().unwrap().0[0], "9");
    d.page.discard_unpresented();
    assert_eq!(d.draw(vec![], &r), None);
    assert_eq!(d.page.fields, Some(Fields::from(&d.draft)));
    for button in [
        Button::Save,
        Button::Calculate,
        Button::Apply,
        Button::Import,
    ] {
        hit(&d.page, button);
    }
}

#[test]
fn discarded_press_cannot_pair_with_the_next_release() {
    let mut d = Layout::new();
    let r = report(Phase::Ready, None);
    d.draw(vec![], &r);
    let pos = d.pos(Button::Save);
    assert_eq!(
        d.draw(vec![Event::PointerMoved(pos), pointer(pos, true)], &r),
        None
    );
    d.page.discard_unpresented();
    assert!(d.page.controls.hits.is_empty());
    assert_eq!(d.draw(vec![pointer(pos, false)], &r), None);
    let pos = d.pos(Button::Save);
    assert_eq!(d.draw(vec![pointer(pos, true)], &r), None);
    assert_eq!(d.draw(vec![pointer(pos, false)], &r), Some(Button::Save));
}

#[test]
fn previous_press_cannot_save_after_revision_or_path_change() {
    let mut d = Layout::new();
    let r = report(Phase::Ready, None);
    for changed_path in [false, true] {
        d.draw(vec![], &r);
        let pos = d.pos(Button::Save);
        assert_eq!(
            d.draw(vec![Event::PointerMoved(pos), pointer(pos, true)], &r),
            None
        );
        if changed_path {
            d.paths.column_design.set_file_name("另一个设计.json");
        } else {
            d.stamp.revision = Scope::default();
        }
        assert_eq!(d.draw(vec![pointer(pos, false)], &r), None);
        assert!(!d.paths.column_design.exists());
    }
}

#[test]
fn narrow_plot_selects_feed_and_kettle_in_two_passes() {
    let mut d = Layout::new();
    d.screen.set_width(310.);
    let data = sample(12);
    let r = report(Phase::Completed, Some(&data));
    d.draw(vec![], &r);
    for section in [Section::Profile, Section::Table] {
        d.page.controls.jump(section);
        d.draw(vec![], &r);
        d.draw(vec![], &r);
        let button = Button::Stage(if section == Section::Profile { 11 } else { 0 }, section);
        let pos = d.pos(button);
        assert!(d
            .draw(vec![Event::PointerMoved(pos), pointer(pos, true)], &r)
            .is_none());
        assert_eq!(d.draw(vec![pointer(pos, false)], &r), Some(button));
        assert!(d
            .page
            .controls
            .intent(input::Command::Navigate(input::Direction::Down)));
        let next = if section == Section::Profile { 12 } else { 1 };
        assert_eq!(d.draw(vec![], &r), Some(Button::Stage(next, section)));
    }
}
