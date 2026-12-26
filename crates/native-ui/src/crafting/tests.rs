//! Use offline layout with long nonsubmittable names. Live validation reads only the login catalogue.
use super::*;
use crate::{hud, Menu};
use egui::{vec2, Event as Raw, PointerButton, Pos2};
use exa_native_client::{
    input::{Edge, Key, Mode},
    settings::{Settings, Startup},
};
use exa_protocol::{CraftResult, CraftStatus, CraftView, Progression, Skill};
use std::path::PathBuf;

mod online;

#[test]
fn two_equal_suffixes_keep_distinct_enabled_and_disabled_tooltips() {
    let ids = [
        0x00112233445566778899aabbccddeeffu128,
        0xffeeddccbbaa998877665544ccddeeff,
    ];
    let ctx = Context::default();
    let mut points = [Pos2::ZERO; 2];
    for n in 0..130 {
        let active = usize::from(n >= 65);
        let mut raw = RawInput {
            time: Some(n as f64 / 60.),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 360.))),
            ..Default::default()
        };
        if n == 1 || n == 65 {
            raw.events.push(Raw::PointerMoved(points[active]));
        }
        let out = ctx.run_ui(raw, |ui| {
            ui.vertical(|ui| {
                let mut drawing = Drawing::default();
                for i in 0..2 {
                    let key = (i == 1).then_some(Button::Row(4));
                    let response = drawing.button(ui, "Tool #ccddeeff", key, false);
                    points[i] = response.rect.center();
                    details::identify_target(response, ids[i].to_be_bytes());
                }
                let mut page = Crafting::default();
                assert!(page.controls.finish(drawing).is_none());
                assert_eq!(page.controls.hits.len(), 1);
                assert_eq!(page.controls.hits[0].0, Button::Row(4));
            });
        });
        if n == 64 || n == 129 {
            let mut found = [false; 2];
            for shape in &out.shapes {
                if let egui::Shape::Text(t) = &shape.shape {
                    for i in 0..2 {
                        if t.galley.text() == format!("{:032x}", ids[i]) {
                            assert!(!t.galley.elided);
                            found[i] = true;
                        }
                    }
                }
            }
            assert_eq!(found, [active == 0, active == 1]);
        }
        out.drop_without_applying_deltas();
    }
}

struct Driver {
    game: Controller,
    ctx: Context,
    menu: Menu,
    hud: hud::Hud,
    settings: Settings,
    page: Crafting,
    size: egui::Vec2,
    sound: bool,
}

fn directory() -> PathBuf {
    crate::host_dir::create("m6d", false)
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
    let intent = game.event(event(Edge::Press), false).intent.unwrap();
    assert!(game.event(event(Edge::Release), true).intent.is_none());
    intent
}

fn pointer(pos: Pos2, pressed: bool) -> Raw {
    Raw::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

fn sample_rows() -> Vec<Recipe> {
    (0..28)
        .map(|i| Recipe {
            id: format!("配方{i}"),
            operation: RecipeOperation::Craft {
                outputs: vec![RecipeOutput::NewTool {
                    item_id: format!("超长名称{}-{i}", "工具".repeat(20)),
                }],
            },
            skill: Skill::Mechanics,
            current_level: 0,
            required_level: 1,
            experience: 2,
            duration_ticks: 60,
            materials: vec![],
            tools: vec![],
            prepare: None,
            targets: vec![],
            reason: Some("技能等级不足".into()),
        })
        .collect()
}

impl Driver {
    fn new(args: &[&str]) -> Self {
        let dir = directory();
        let start = Startup::resolve(args, &dir, Some(&dir), |k| {
            (k == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
        })
        .unwrap();
        let (mut game, file) =
            Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
        if !game.frame().demo {
            assert!(game.set_identity_path(dir.join("client.uuid")));
        }
        let _ = game.focus(true);
        let ctx = Context::default();
        theme::style(&ctx);
        let mut d = Self {
            game,
            ctx,
            menu: Menu::new(&start, &file.values),
            hud: hud::Hud::default(),
            settings: file.values,
            page: Crafting::default(),
            size: vec2(1120., 850.),
            sound: true,
        };
        if d.game.frame().demo {
            let _ = d.game.set_ui(Crafting::ui());
            d.page.scope = Some(d.game.frame().scope);
            d.page.controls.list = true;
            d.page.row = Some(0);
            d.idle();
        }
        d
    }

    fn draw(&mut self, events: Vec<Raw>) -> Output {
        let editing = self.page.editing();
        let screen = Rect::from_min_size(Pos2::ZERO, self.size);
        let mut raw = RawInput {
            screen_rect: Some(screen),
            events,
            focused: true,
            ..Default::default()
        };
        let frame = self.game.frame();
        let rows;
        let owner;
        let mut pass = if frame.demo {
            rows = sample_rows();
            owner = CraftView {
                progression: Progression::new(1).unwrap(),
                active: None,
                request_id: 0,
                result: None,
            };
            let mut state = self.game.craft_state();
            state.owner = Some(&owner);
            state.unavailable = None;
            self.page.controls.input(&mut raw);
            Pass {
                page: &mut self.page,
                book: Book {
                    frame: self.game.frame(),
                    state,
                    rows: &rows,
                },
                sound: self.sound,
                close: false,
                drawn: None,
            }
        } else {
            self.page.begin(&self.game, &mut raw, self.sound)
        };
        assert!(editing || !raw.events.iter().any(|e| matches!(e, Raw::Key { .. })));
        let view = hud::View::new(&self.game, Panel::Craft, &self.settings);
        let mut overlay = self.hud.begin(&self.ctx, &frame, &mut raw, view);
        let mut body = Rect::NOTHING;
        let output = self.menu.run_with(&self.ctx, raw, &frame, |ui| {
            body = overlay.show(ui).unwrap();
            assert!(body.top() > screen.top());
            pass.show(ui, body);
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("Check repeated layout");
            }
        });
        assert_eq!(output.full.platform_output.num_completed_passes, 2);
        assert!(output.cue.is_none());
        output.full.drop_without_applying_deltas();
        let hud_out = overlay.finish(&self.ctx);
        assert!(!hud_out.consumed && hud_out.cue.is_none());
        let result = pass.finish(&self.ctx);
        assert_eq!(result.scope, frame.scope);
        assert!(result.error.is_none());
        assert!(result.consumed);
        for (_, hit) in &self.page.controls.hits {
            if hit.is_positive() {
                assert!(body.contains_rect(*hit), "{body:?} {hit:?}");
            }
        }
        result
    }

    fn idle(&mut self) {
        let out = self.draw(vec![]);
        assert!(out.cue.is_none() && out.request.is_none() && out.ui.is_none());
    }

    fn key(&mut self, key: Key, shift: bool, raw: egui::Key) -> Output {
        let intent = tap(&mut self.game, key, shift);
        assert!(self.page.intent(&intent));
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

    fn rect(&self, key: Button) -> Rect {
        self.page
            .controls
            .hits
            .iter()
            .find(|h| h.0 == key)
            .unwrap_or_else(|| panic!("missing control {key:?}"))
            .1
    }

    fn press(&mut self, key: Button) -> Pos2 {
        let rect = self.rect(key);
        assert!(rect.is_positive(), "invisible {key:?} {rect:?}");
        let pos = rect.center();
        let out = self.draw(vec![Raw::PointerMoved(pos), pointer(pos, true)]);
        assert!(out.request.is_none() && out.cue.is_none());
        pos
    }

    fn click(&mut self, key: Button) -> Output {
        let pos = self.press(key);
        let out = self.draw(vec![pointer(pos, false)]);
        assert_eq!(out.cue, self.sound.then_some(Cue::Click), "{key:?}");
        out
    }
}

#[test]
fn two_pass_keyboard_mouse_and_navigation() {
    let mut d = Driver::new(&["--demo"]);
    let next = d.key(Key::F6, false, egui::Key::F6);
    assert!(next.cue.is_none());
    assert_eq!(d.page.controls.focus, Some(Button::Leave(Panel::Inventory)));
    let _ = d.key(Key::F6, true, egui::Key::F6);
    assert_eq!(d.page.controls.focus, Some(Button::Row(27)));
    d.idle();
    assert!(d.rect(Button::Row(27)).is_positive());
    let result = d.key(Key::Enter, false, egui::Key::Enter);
    assert_eq!(result.cue, Some(Cue::Click));
    assert_eq!(d.page.row, Some(27));
    d.idle();
    d.sound = false;
    let _ = d.click(Button::Tab(Tab::Skills));
    assert_eq!(d.page.tab, Tab::Skills);
    d.idle();
    let out = d.key(Key::C, false, egui::Key::C);
    assert_eq!(out.ui.unwrap().panel, Panel::Inventory);
    assert!(out.request.is_none() && out.cue.is_none());
}

#[test]
fn compact_layout_preserves_scroll_and_back() {
    let mut d = Driver::new(&["--demo"]);
    d.size = vec2(336., 400.);
    d.idle();
    let _ = d.key(Key::PageDown, false, egui::Key::PageDown);
    d.idle();
    assert!(d.page.controls.offsets[1] > 0.);
    let _ = d.key(Key::PageUp, false, egui::Key::PageUp);
    d.idle();
    assert_eq!(d.page.controls.offsets[1], 0.);
    let _ = d.click(Button::Row(0));
    d.idle();
    assert!(!d.page.controls.list);
    let _ = d.click(Button::List);
    d.idle();
    assert!(d.page.controls.list);
    let close = d.click(Button::Leave(Panel::None));
    assert_eq!(close.ui, Some(controller::Ui::default()));
}

#[test]
fn consumed_shortcuts_raw_keys_and_hidden_focus_do_not_activate() {
    let mut d = Driver::new(&["--demo"]);
    let mut command = tap(&mut d.game, Key::C, false);
    command.inventory = Some(exa_native_client::inventory::Shortcut::Unavailable);
    assert!(!d.page.intent(&command));
    command.inventory = None;
    command.scope = Scope::default();
    assert!(!d.page.intent(&command));
    let raw = d.draw(vec![Raw::Key {
        key: egui::Key::Escape,
        pressed: true,
        physical_key: None,
        repeat: false,
        modifiers: Default::default(),
    }]);
    assert!(raw.ui.is_none() && raw.cue.is_none() && raw.request.is_none());
    let _ = d.click(Button::Row(1));
    d.idle();
    let _ = d.key(Key::PageDown, false, egui::Key::PageDown);
    d.idle();
    assert!(!d.rect(Button::Row(1)).is_positive());
    let hidden = d.key(Key::Space, false, egui::Key::Space);
    assert!(hidden.request.is_none() && hidden.cue.is_none());
    d.idle();
    assert!(d.rect(Button::Row(1)).is_positive());
    let close = d.key(Key::Escape, false, egui::Key::Escape);
    assert_eq!(close.ui, Some(controller::Ui::default()));
}

#[test]
fn stale_press_and_demo_cannot_submit() {
    let mut d = Driver::new(&["--demo"]);
    let pos = d.press(Button::Tab(Tab::Skills));
    d.page.reset();
    let out = d.draw(vec![pointer(pos, false)]);
    assert!(out.cue.is_none() && out.request.is_none());
    assert_eq!(d.page.tab, Tab::Make);
    let mut input = RawInput::default();
    let out = d.page.begin(&d.game, &mut input, true).finish(&d.ctx);
    assert_eq!(out.ui, Some(controller::Ui::default()));
    assert!(out.request.is_none());
}

#[test]
fn reused_or_older_receipt_is_not_the_watermark() {
    let mut owner = CraftView {
        progression: Progression::new(1).unwrap(),
        active: None,
        request_id: 11,
        result: Some(CraftResult {
            request_id: 10,
            status: CraftStatus::Success,
            message: "结算成功".into(),
        }),
    };
    let job = (10, "轮轴".to_owned());
    let render = |view: &CraftView, event| details::receipt(view, event, Some(&job)).unwrap();
    assert!(
        render(&owner, Event::Started).contains("已开工"),
        "Missing craft start message"
    );
    let end = render(&owner, Event::Completed);
    assert!(
        end.contains("#10") && end.contains("轮轴 已完成"),
        "Missing completed axle or job number"
    );
    let result = owner.result.as_mut().unwrap();
    result.request_id = 11;
    result.status = CraftStatus::Rejected;
    result.message = "行动已结束".into();
    let rejected = render(&owner, Event::Rejected);
    assert!(
        rejected.contains("行动已结束") && !rejected.contains("轮轴"),
        "Expired action leaked the recipe"
    );
}

#[test]
fn search_handles_ime_confirmation_and_shortcuts_on_relayout() {
    let mut d = Driver::new(&["--demo"]);
    for _ in 0..12 {
        let _ = d.key(Key::F6, false, egui::Key::F6);
        if d.page.controls.focus == Some(Button::Search) {
            break;
        }
    }
    assert_eq!(d.page.controls.focus, Some(Button::Search));
    let _ = d.key(Key::Enter, false, egui::Key::Enter);
    d.idle();
    assert!(d.page.editing());
    let raw_key = |key| Raw::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    let out = d.draw(vec![
        Raw::Ime(egui::ImeEvent::Commit("工具".into())),
        raw_key(egui::Key::Enter),
    ]);
    assert!(out.ui.is_none() && out.request.is_none() && d.page.editing());
    assert_eq!(d.page.query, "工具");
    for key in [Key::C, Key::Space, Key::Enter] {
        let intent = tap(&mut d.game, key, false);
        assert!(!d.page.intent(&intent));
    }
    let out = d.draw(vec![Raw::Text(" c/".into()), raw_key(egui::Key::Enter)]);
    assert_eq!(d.page.query, "工具 c/");
    assert!(!d.page.editing() && out.request.is_none() && out.ui.is_none() && out.slash.is_none());
    d.idle();
    assert!(!d
        .page
        .controls
        .hits
        .iter()
        .any(|(key, _)| matches!(key, Button::Row(_))));
    let _ = d.click(Button::Reset);
    d.idle();
    assert!(d.page.query.is_empty() && d.rect(Button::Row(0)).is_positive());
}
