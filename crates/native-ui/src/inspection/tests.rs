//! Offline fixtures supply read-only fields. Isolated loopback servers publish interactive devices.
use super::*;
use crate::{hud, Menu};
use egui::{vec2, Event, PointerButton, Pos2};
use exa_native_client::{
    input::{Edge, Key},
    settings::{Settings, Startup},
};
use exa_protocol::{AssemblyLine, AssemblyReport, AssemblyStatus, EquipmentReading};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

mod online;
mod tank;

#[test]
fn current_opening_uses_readable_inert_labels() {
    let ctx = Context::default();
    if let Err(error) = theme::fonts::install_windows(&ctx) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        eprintln!("Cannot check valve labels without an installed Chinese font");
        return;
    }
    let labels = ["全关", "25%", "50%", "75%", "全开"];
    let output = ctx.run_ui(RawInput::default(), |ui| {
        for label in labels {
            assert!(!layout::current_opening(ui, label).sense.senses_click());
        }
    });
    let mut rows = Vec::new();
    for s in &output.shapes {
        if let egui::Shape::Text(t) = &s.shape {
            rows.push(t.galley.text().to_owned());
        }
    }
    output.drop_without_applying_deltas();
    assert_eq!(rows.len(), labels.len());
    for (text, label) in rows.iter().zip(labels) {
        assert!(
            ctx.fonts_mut(|f| f.has_glyphs(&theme::display(16.), text)),
            "Selected valve button contains an unsupported glyph"
        );
        assert!(
            text == &format!("当前 {label}"),
            "Wrong selected valve label"
        );
    }
}

impl<T: Clone + PartialEq> Inspection<T> {
    pub(crate) fn begin_fixture(
        &mut self,
        raw: &mut RawInput,
        extra: Supplement<T>,
    ) -> Pass<'_, T> {
        let target = extra.target;
        let active = raw.focused.then_some(target);
        self.prepare(raw, active);
        Pass {
            page: self,
            scope: target.scope,
            panel: None,
            extra: Some(extra),
            sound: true,
            v5: true,
            drawn: None,
        }
    }

    pub(crate) fn extra_hits(&self) -> impl Iterator<Item = (&T, Rect)> + '_ {
        self.controls.hits.iter().filter_map(|(button, rect)| {
            if let Button::Extra(action) = button {
                Some((action, *rect))
            } else {
                None
            }
        })
    }
}

impl<T: Clone + PartialEq> Pass<'_, T> {
    pub(crate) fn show_fixture(&mut self, ui: &mut Ui, area: Rect, device: &Equipment) {
        self.show_named_fixture(ui, area, device, &"名称很长的设备".repeat(8));
    }

    fn show_named_fixture(&mut self, ui: &mut Ui, area: Rect, device: &Equipment, name: &str) {
        let rect = area.intersect(ui.clip_rect());
        if !rect.is_positive() || self.page.target.is_none() {
            self.drawn = None;
            return;
        }
        let view = View {
            name,
            device,
            supported: false,
            meters: Instruments::read(device),
            ports: exa_client::presentation::equipment_ports(device)
                .into_iter()
                .map(|p| Port {
                    id: p.id,
                    circuit: p.circuit,
                    position: p.position,
                    normal: p.normal,
                    role: None,
                })
                .collect(),
            feedback: &Feedback::Idle,
            assembly: Assembly::Idle,
            error: "",
        };
        self.drawn = Some(Drawing::layout(ui, rect, self, &view, self.drawn.as_ref()));
    }
}

fn device(kind: Kind) -> Equipment {
    Equipment {
        kind,
        id: 5,
        revision: 7,
        origin: [1, 2, 3],
        axis: 0,
        pipe_ends: None,
        tank_size: None,
        column_design: kind.is_column().then(Default::default),
        utility: kind.initial_utility(),
        contents: vec![],
        internal_energy_j: 0.,
        enabled: false,
        unit_enabled: false,
        opening: 0.5,
        pump_reversed: false,
        thermal: kind.has_thermal_control().then(ThermalSettings::default),
        reading: None,
    }
}

fn tap(game: &mut Controller, key: Key, shift: bool) -> controller::Effects<'static> {
    let event = |edge| input::Event::Key {
        logical: key,
        physical: key,
        edge,
        modifiers: input::Modifiers {
            shift,
            ..Default::default()
        },
    };
    let effects = game.event(event(Edge::Press), false);
    assert!(game.event(event(Edge::Release), true).intent.is_none());
    effects
}

// Roaming has no equipment. Controller immediately closes inspection without a real target.
// Read-only fixtures use the same Input mapping. Live tests pass each key through Controller::event.
fn fixture_key(scope: Scope, key: Key, shift: bool) -> Intent<'static> {
    let mut keys = input::Input::new(input::Mode::Virtual);
    let _ = keys.sync(input::Context {
        focused: true,
        world: Some(input::World::default()),
        panel: Panel::Inspection,
        focus: Focus::Control,
        ..Default::default()
    });
    let event = input::Event::Key {
        logical: key,
        physical: key,
        edge: Edge::Press,
        modifiers: input::Modifiers {
            shift,
            ..Default::default()
        },
    };
    Intent {
        scope,
        view: keys.view(),
        command: keys.event(event, false).command.unwrap(),
        inventory: None,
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

struct Driver {
    game: Controller,
    ctx: Context,
    hud: hud::Hud,
    settings: Settings,
    menu: Menu,
    page: Inspection,
    fixture: Option<Equipment>,
    size: egui::Vec2,
    time: f64,
    v5: bool,
    labels: String,
    complete: Vec<String>,
}

impl Driver {
    fn new(online: bool) -> Self {
        Self::open(if online {
            &["--singleplayer"]
        } else {
            &["--demo"]
        })
    }

    fn open(args: &[&str]) -> Self {
        let online = !args.contains(&"--demo");
        let root = std::env::var_os("EXA_HOST_TEST_DIR").map(PathBuf::from);
        assert!(!online || root.is_some());
        let root =
            root.unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"));
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = root.join(format!("inspection-ui-{stamp}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::create_dir(&dir).unwrap();
        eprintln!("inspection directory {dir:?}");
        let start = Startup::resolve(args, &dir, Some(&dir), |k| {
            (k == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
        })
        .unwrap();
        let (mut game, file) =
            Controller::open_with_launcher(&start, input::Mode::Virtual, exa_local_server::start)
                .unwrap();
        if online {
            assert!(game.set_identity_path(dir.join("client.uuid")));
        }
        let _ = game.focus(true);
        let ctx = Context::default();
        theme::style(&ctx);
        Self {
            ctx,
            game,
            menu: Menu::new(&start, &file.values),
            hud: hud::Hud::default(),
            settings: file.values,
            page: Inspection::default(),
            fixture: (!online).then(|| device(Kind::Generator)),
            size: vec2(1100., 850.),
            time: 0.,
            v5: true,
            labels: String::new(),
            complete: Vec::new(),
        }
    }

    fn draw(&mut self, events: Vec<Event>) -> Output {
        self.time += 1. / 30.;
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            time: Some(self.time),
            focused: true,
            ..Default::default()
        };
        let frame = self.game.frame();
        self.menu.sync(&frame);
        let mut pass = if let Some(d) = &self.fixture {
            let target = Target {
                id: d.id,
                revision: d.revision,
                scope: frame.scope,
            };
            let mut pass = self.page.begin_fixture(
                &mut raw,
                Supplement {
                    target,
                    rows: vec![
                        Row::Warning("测试长提示".repeat(60)),
                        Row::Button {
                            label: "禁用".into(),
                            action: None,
                        },
                    ],
                },
            );
            pass.v5 = self.v5;
            pass
        } else {
            self.page.begin(&self.game, &mut raw, true, self.v5)
        };
        assert!(!raw.events.iter().any(|e| matches!(
            e,
            Event::Key {
                key: egui::Key::Escape
                    | egui::Key::Tab
                    | egui::Key::PageDown
                    | egui::Key::PageUp
                    | egui::Key::Enter,
                ..
            }
        )));
        let view = hud::View::new(&self.game, Panel::Inspection, &self.settings);
        let mut hud = self.hud.begin(&self.ctx, &frame, &mut raw, view);
        let mut area = Rect::NOTHING;
        let output = self.menu.run_with(&self.ctx, raw, &frame, |ui| {
            area = hud.show(ui).unwrap();
            assert!(area.top() > 0.);
            if let Some(d) = &self.fixture {
                pass.show_fixture(ui, area, d);
            } else {
                pass.show(ui, area);
            }
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("Check repeated layout");
            }
        });
        assert_eq!(output.full.platform_output.num_completed_passes, 2);
        assert!(!output.consumed && output.cue.is_none());
        self.labels.clear();
        self.complete.clear();
        for shape in &output.full.shapes {
            if let egui::Shape::Text(t) = &shape.shape {
                let rect = t.galley.rect.translate(t.pos.to_vec2());
                if !t.galley.elided && rect.is_positive() && shape.clip_rect.contains_rect(rect) {
                    self.complete.push(t.galley.text().to_owned());
                }
                self.labels.push_str(t.galley.text());
                self.labels.push('\n');
            }
        }
        output.full.drop_without_applying_deltas();
        assert!(!hud.finish(&self.ctx).consumed);
        let out = pass.finish(&self.ctx);
        assert!(out.consumed);
        assert_eq!(out.scope, frame.scope);
        for (_, hit) in &self.page.controls.hits {
            assert!(!hit.is_positive() || area.contains_rect(*hit));
        }
        out
    }

    fn idle(&mut self) {
        let out = self.draw(vec![]);
        assert!(out.cue.is_none() && out.request.is_none() && out.error.is_none());
    }

    fn key(&mut self, key: Key, shift: bool, raw: egui::Key) -> Output {
        let intent = if self.fixture.is_some() {
            fixture_key(self.game.frame().scope, key, shift)
        } else {
            tap(&mut self.game, key, shift).intent.unwrap()
        };
        assert!(self.page.intent(&intent));
        self.draw(vec![Event::Key {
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

    fn pos(&self, key: &Button<()>) -> Pos2 {
        let rect = self
            .page
            .controls
            .hits
            .iter()
            .find(|h| &h.0 == key)
            .unwrap()
            .1;
        assert!(rect.is_positive(), "{key:?} {rect:?}");
        rect.center()
    }
}

#[test]
fn fixture_exposes_only_enabled_extra_actions() {
    let ctx = Context::default();
    theme::style(&ctx);
    let mut page = Inspection::default();
    let d = device(Kind::Generator);
    let mut raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 850.))),
        focused: true,
        ..Default::default()
    };
    let extra = Supplement {
        target: Target {
            id: d.id,
            revision: d.revision,
            scope: Scope::default(),
        },
        rows: vec![
            Row::Button {
                label: "禁用".into(),
                action: None,
            },
            Row::Button {
                label: "选择燃料".into(),
                action: Some(17_u32),
            },
        ],
    };
    let mut pass = page.begin_fixture(&mut raw, extra);
    let output = ctx.run_ui(raw, |ui| {
        let area = ui.max_rect();
        pass.show_fixture(ui, area, &d);
    });
    output.drop_without_applying_deltas();
    assert!(pass.finish(&ctx).request.is_none());
    let mut hits = page.extra_hits();
    let (action, rect) = hits.next().unwrap();
    assert_eq!(*action, 17);
    assert!(rect.is_positive());
    assert!(hits.next().is_none());
}

#[test]
fn narrow_scroll_focus_multiframe_and_close() {
    let mut d = Driver::new(false);
    d.size = vec2(320., 380.);
    d.idle();
    d.idle();
    assert_eq!(d.page.controls.hits.len(), 2);
    let _ = d.key(Key::PageDown, false, egui::Key::PageDown);
    d.idle();
    assert!(d.page.controls.offset > 0.);
    let _ = d.key(Key::PageUp, false, egui::Key::PageUp);
    d.idle();
    assert_eq!(d.page.controls.offset, 0.);
    let _ = d.key(Key::Tab, true, egui::Key::Tab);
    d.idle();
    assert_eq!(d.page.controls.focus, Some(Button::Details));
    let _ = d.pos(&Button::Details);
    let out = d.key(Key::Enter, false, egui::Key::Enter);
    assert!(d.page.details && out.request.is_none());
    assert_eq!(out.cue, Some(Cue::Click));
    d.idle();
    let _ = d.key(Key::Tab, false, egui::Key::Tab);
    assert_eq!(d.page.controls.focus, Some(Button::Close));
    let out = d.key(Key::Escape, false, egui::Key::Escape);
    assert_eq!(out.ui, Some(controller::Ui::default()));
    assert!(d.page.target.is_some());
    let _ = d.page.set_ui(&mut d.game, out.ui.unwrap());
    assert!(d.page.target.is_none());
}

#[test]
fn only_presented_presses_pair_and_old_navigation_cannot_reactivate() {
    let mut d = Driver::new(false);
    d.idle();
    d.page.presented();
    let pos = d.pos(&Button::Close);
    let _ = d.draw(pointer(pos, true));
    d.page.discard_unpresented();
    assert!(d.draw(pointer(pos, false)).ui.is_none());
    d.page.presented();
    let _ = d.draw(pointer(pos, true));
    d.page.presented();
    let close = d.draw(pointer(pos, false));
    assert_eq!(close.ui, Some(controller::Ui::default()));
    d.page.discard_unpresented();
    assert!(d.page.controls.focus.is_none());
    let _ = d.key(Key::Tab, false, egui::Key::Tab);
    d.page.presented();
    let _ = d.key(Key::Tab, true, egui::Key::Tab);
    d.page.discard_unpresented();
    assert_eq!(d.page.controls.focus, Some(Button::Close));
    let close = d.key(Key::Enter, false, egui::Key::Enter);
    assert_eq!(close.ui, Some(controller::Ui::default()));
    d.page.discard_unpresented();
    d.fixture.as_mut().unwrap().revision += 1;
    d.idle();
    d.page.discard_unpresented();
    assert!(d.page.controls.hits.is_empty());
    assert!(d.page.controls.focus.is_none());
    assert_eq!(d.page.target.unwrap().revision, 8);
    assert!(d.key(Key::Enter, false, egui::Key::Enter).ui.is_none());
}

#[test]
fn stale_press_scope_and_blur() {
    let mut d = Driver::new(false);
    d.idle();
    d.idle();
    let pos = d.pos(&Button::Close);
    let _ = d.draw(pointer(pos, true));
    d.fixture.as_mut().unwrap().revision += 1;
    let out = d.draw(pointer(pos, false));
    assert!(out.ui.is_none() && out.cue.is_none());
    let mut intent = fixture_key(d.game.frame().scope, Key::Tab, false);
    intent.inventory = Some(exa_native_client::inventory::Shortcut::Unavailable);
    assert!(!d.page.intent(&intent));
    intent.inventory = None;
    intent.scope = Scope::default();
    assert!(!d.page.intent(&intent));
    let _ = d.game.focus(false);
    let mut raw = RawInput {
        focused: false,
        events: pointer(pos, false),
        ..Default::default()
    };
    let out = d.page.begin(&d.game, &mut raw, true, true).finish(&d.ctx);
    assert_eq!(out.error, Some(CommandError::Unavailable));
    assert_eq!(raw.events, [Event::PointerGone]);
    assert!(out.request.is_none());
}

#[test]
fn diagrams_and_fallback_for_every_device() {
    let mut d = Driver::new(false);
    for kind in Kind::ALL {
        d.fixture = Some(device(kind));
        for v5 in [true, false] {
            d.v5 = v5;
            d.idle();
            assert_eq!(d.page.controls.hits.len(), 1 + usize::from(v5));
        }
    }
}

#[test]
fn live_channels_are_independent_and_pause_clears_both_views() {
    use exa_protocol::{ControlState, ReadingQuality, ThermalReading};
    let mut d = Driver::new(false);
    let mut exchanger = device(Kind::HeatExchanger);
    exchanger.reading = Some(EquipmentReading {
        volume_m3: 0.,
        capacity_m3: 0.,
        status: "idle".into(),
        temperature_k: None,
        pressure_pa: None,
        flow_m3_s: 0.,
        thermal: Some(ThermalReading {
            flow_m3_s: [0.002, -0.002],
            inlet_temperature_k: [None, Some(290.)],
            outlet_temperature_k: [Some(345.), None],
            heat_w: -1200.,
            quality: ReadingQuality::NoFlow,
            control_state: ControlState::Limited,
            ..Default::default()
        }),
    });
    d.fixture = Some(exchanger);
    for v5 in [true, false] {
        d.v5 = v5;
        for status in ["idle", "暂停：仪表故障"] {
            d.fixture.as_mut().unwrap().reading.as_mut().unwrap().status = status.into();
            d.idle();
            for field in [
                "+2.000 L/s",
                "−2.000 L/s",
                "−1.200 kW",
                "345.000 K",
                "热控受限",
            ] {
                assert_eq!(
                    d.labels.contains(field),
                    status == "idle",
                    "Unexpected reading visibility"
                );
            }
            assert!(!d.labels.contains("0.000 L/s"));
            if status != "idle" {
                assert!(
                    d.labels.contains(status) && d.labels.contains("热过程未测"),
                    "Wrong process status or missing measurement warning"
                );
            }
        }
    }
}

#[test]
fn no_sample_is_not_zero_and_small_signed_values_survive() {
    assert!(
        readings::flow(None) == "未测",
        "Missing flow appeared measured"
    );
    assert!(
        readings::flow(Some(f64::INFINITY)) == "未测",
        "Nonfinite flow appeared measured"
    );
    assert_eq!(readings::flow(Some(-0.)), "0.000 L/s");
    assert_eq!(readings::flow(Some(-1e-9)), "−<0.0005 L/s");
    assert_eq!(readings::flow(Some(0.012)), "+12.000 L/s");
    assert!(readings::liquid((0.00025, 2.)).contains("0.250 L"));
    assert!(readings::liquid((1e-10, 2.)).contains("<0.0005 L"));
    let mut tank = device(Kind::Tank);
    tank.reading = Some(EquipmentReading {
        volume_m3: 1.,
        capacity_m3: 2.,
        status: "暂停：故障".into(),
        temperature_k: Some(300.),
        pressure_pa: None,
        flow_m3_s: 0.,
        thermal: None,
    });
    assert_eq!(Instruments::read(&tank).liquid_m3, None);
    tank.reading.as_mut().unwrap().status = "idle".into();
    assert_eq!(Instruments::read(&tank).liquid_m3, Some((1., 2.)));
}

#[test]
fn thermal_input_and_feedback_distinguish_local_and_remote() {
    let mut s = ThermalSettings {
        mode: Mode::Manual,
        ..Default::default()
    };
    assert_eq!(layout::parse(&s, "25").unwrap().duty_fraction, 0.25);
    for bad in ["", "NaN", "1e999", "-1", "101"] {
        assert!(layout::parse(&s, bad).is_none());
    }
    s.mode = Mode::OutletTemperature;
    assert_eq!(
        layout::parse(&s, "325.5").unwrap().target_temperature_k,
        325.5
    );
    assert!(layout::parse(&s, "249").is_none());
    let c = model::Change::Pump(true);
    for (state, message) in [
        (Feedback::Sent(c.clone()), "等待"),
        (Feedback::Confirmed(c.clone()), "无法判定操作者"),
        (Feedback::Conflict(c.clone()), "冲突"),
        (Feedback::Unconfirmed(c), "未确认"),
    ] {
        assert!(readings::feedback(&state).unwrap().1.contains(message));
    }
}

#[test]
fn editing_owns_text_and_tab_returns_to_buttons() {
    let ctx = Context::default();
    theme::style(&ctx);
    let target = Target {
        scope: Scope::default(),
        id: 1,
        revision: 5,
    };
    let mut page = Inspection::<()> {
        target: Some(target),
        number: Some(String::new()),
        ..Default::default()
    };
    page.controls.focus = Some(Button::Number);
    let render = |page: &mut Inspection, events| {
        let mut input = RawInput {
            events,
            ..Default::default()
        };
        page.prepare(&mut input, Some(target));
        let mut draw = Drawing {
            hits: vec![],
            click: None,
            number: page.number.clone(),
            offset: 0.,
            height: 400.,
        };
        let output = ctx.run_ui(input, |ui| {
            draw.hits.clear();
            draw.editor(ui, &page.controls, 100., true, page.editor_epoch);
            draw.button(ui, &page.controls, "收起详情", Some(Button::Details));
        });
        output.drop_without_applying_deltas();
        Pass {
            scope: target.scope,
            page,
            panel: None,
            extra: None,
            sound: true,
            v5: true,
            drawn: Some(draw),
        }
        .finish(&ctx)
    };
    let out = render(&mut page, vec![]);
    assert_eq!(out.ui, Some(ui(Focus::Text)));
    let _ = render(&mut page, vec![Event::Text("25".into())]);
    assert_eq!(page.number.as_deref(), Some("25"));
    page.presented();
    let close = fixture_key(target.scope, Key::Escape, false);
    assert!(page.intent(&close));
    let out = render(&mut page, vec![]);
    assert_eq!(out.ui, Some(controller::Ui::default()));
    assert_eq!(
        page.number.as_deref(),
        Some("25"),
        "Numeric draft discarded before presentation"
    );
    page.discard_unpresented();
    let tab = fixture_key(target.scope, Key::Tab, false);
    assert!(page.intent(&tab));
    let out = render(&mut page, vec![]);
    assert_eq!(out.ui, Some(ui(Focus::Control)));
    page.discard_unpresented();
    assert!(page.editing);
    assert_eq!(page.controls.focus, Some(Button::Number));
    let _ = render(&mut page, vec![Event::Text("8".into())]);
    assert_ne!(page.number.as_deref(), Some("25"));
    page.discard_unpresented();
    assert_eq!(page.number.as_deref(), Some("25"));
    // Simulate Tab arriving after set_ui changes scope but before its first draw.
    page.controls.rebind();
    assert!(page.intent(&tab));
    let out = render(&mut page, vec![]);
    assert_eq!(out.ui, Some(ui(Focus::Control)));
    assert_eq!(page.controls.focus, Some(Button::Details));
}

#[test]
fn report_scope_lines_and_invalidation() {
    let mut r = AssemblyReport {
        master_id: 11,
        request_id: 4,
        master_kind: Kind::RefluxColumn,
        message: String::new(),
        status: AssemblyStatus::Incomplete,
        lines: vec![AssemblyLine {
            port: 7,
            valid: false,
            tank_id: None,
            pump_id: Some(25),
            valve_id: None,
            message: "断管".into(),
        }],
    };
    assert!(
        report::scope(Kind::Column).unwrap().1.contains("三口塔"),
        "Wrong three-port column scope"
    );
    assert!(
        report::scope(Kind::RefluxColumn)
            .unwrap()
            .1
            .contains("九条"),
        "Wrong reflux circuit count"
    );
    assert!(
        report::scope(Kind::HeatExchanger)
            .unwrap()
            .1
            .contains("进出罐"),
        "Missing exchanger tank scope"
    );
    let text = report::line(r.master_kind, &r.lines[0]);
    for part in ["再沸蒸气返回", "泵 #25", "断管"] {
        assert!(text.contains(part));
    }
    for (s, word) in [
        (AssemblyStatus::Complete, "接管完整"),
        (AssemblyStatus::Incomplete, "不完整"),
        (AssemblyStatus::Stale, "已失效"),
        (AssemblyStatus::Rejected, "拒绝"),
    ] {
        r.status = s;
        assert!(report::status(Assembly::Report(&r)).1.contains(word));
    }
    assert!(
        report::status(Assembly::Invalidated).1.contains("失效"),
        "Missing invalidation notice"
    );
    assert!(
        report::status(Assembly::Waiting).1.contains("等待"),
        "Missing waiting notice"
    );
    assert!(
        report::status(Assembly::Retry).1.contains("重新检查"),
        "Missing retry notice"
    );
}
