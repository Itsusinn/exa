//! CPU layout uses nonsubmittable samples. Live tests use real Build and frozen Action values.
use super::*;
use crate::{hud, Menu};
use egui::{vec2, Event as Raw, PointerButton, Pos2};
use exa_native_client::{
    input::{Edge, Key, Mode},
    settings::{Paths, Settings, Startup},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

mod online;

struct Driver {
    game: Controller,
    ctx: Context,
    menu: Menu,
    hud: hud::Hud,
    settings: Settings,
    paths: Paths,
    page: Specs,
    sample: Option<Selection>,
    size: egui::Vec2,
    title: String,
}

fn directory() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = std::env::var_os("EXA_HOST_TEST_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        PathBuf::from,
    );
    fs::create_dir_all(&root).unwrap();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = root.join(format!(
        "m8e1-{stamp}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    eprintln!("isolated specification directory {dir:?}");
    dir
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

impl Driver {
    fn new(mode: &str) -> Self {
        let dir = directory();
        let start = Startup::resolve([mode], &dir, Some(&dir), |key| match key {
            "EXA_SAVE_PATH" => Some(dir.join("world.bin").into_os_string()),
            "EXA_COLUMN_DESIGN_PATH" => Some(dir.join("塔体.json").into_os_string()),
            _ => None,
        })
        .unwrap();
        let (mut game, file) =
            Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
        if !game.frame().demo {
            assert!(game.set_identity_path(dir.join("id")));
        }
        let _ = game.focus(true);
        let ctx = Context::default();
        theme::style(&ctx);
        Self {
            game,
            ctx,
            menu: Menu::new(&start, &file.values),
            hud: hud::Hud::default(),
            settings: file.values,
            paths: start.paths,
            page: Specs::default(),
            sample: None,
            size: vec2(940., 720.),
            title: "常压储罐".into(),
        }
    }

    fn sample(kind: Kind) -> Self {
        let mut d = Self::new("--demo");
        let _ = d.game.set_ui(controller::Ui {
            panel: Panel::Build,
            focus: Focus::Control,
            ..Default::default()
        });
        d.sample = Some(Selection {
            scope: d.game.frame().scope,
            rotation: [0.; 2],
            slot: 0,
            revision: 15,
            kind,
            target: Some((1, 4)),
            tank: (!kind.is_column()).then(TankSize::default),
            column: None,
        });
        d.idle();
        d
    }

    fn draw(&mut self, events: Vec<Raw>) -> Output {
        let screen = Rect::from_min_size(Pos2::ZERO, self.size);
        let mut raw = RawInput {
            screen_rect: Some(screen),
            events,
            focused: true,
            ..Default::default()
        };
        let frame = self.game.frame();
        let mut pass = if frame.demo {
            let close = !self.page.prepare(self.sample.clone(), &mut raw);
            Pass {
                page: &mut self.page,
                scope: frame.scope,
                build: None,
                title: &self.title,
                sound: true,
                close,
                drawn: None,
            }
        } else {
            self.page.begin(&self.game, &mut raw, true)
        };
        assert!(!raw.events.iter().any(|e| matches!(
            e,
            Raw::Key {
                key: egui::Key::F6 | egui::Key::Tab | egui::Key::Escape,
                ..
            }
        )));
        let view = hud::View::new(&self.game, Panel::Build, &self.settings);
        let mut overlay = self.hud.begin(&self.ctx, &frame, &mut raw, view);
        let mut body = Rect::NOTHING;
        let out = self.menu.run_with(&self.ctx, raw, &frame, |ui| {
            body = overlay.show(ui).unwrap();
            assert!(body.top() > screen.top());
            pass.show(ui, body);
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("Check repeated layout");
            }
        });
        assert_eq!(out.full.platform_output.num_completed_passes, 2);
        assert!(out.cue.is_none());
        out.full.drop_without_applying_deltas();
        let hud_out = overlay.finish(&self.ctx);
        assert!(!hud_out.consumed && hud_out.cue.is_none());
        let result = pass.finish(&self.ctx);
        assert_eq!(result.scope, frame.scope);
        assert!(result.consumed);
        for (_, hit) in &self.page.controls.hits {
            assert!(!hit.is_positive() || body.contains_rect(*hit));
        }
        result
    }

    fn idle(&mut self) {
        let out = self.draw(vec![]);
        assert!(
            out.ui.is_none() && out.request.is_none() && out.import.is_none() && out.cue.is_none()
        );
        self.page.presented();
    }

    fn key(&mut self, key: Key, shift: bool, raw: egui::Key) -> Output {
        assert!(self.page.intent(&tap(&mut self.game, key, shift)));
        let out = self.draw(vec![Raw::Key {
            key: raw,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                shift,
                ..Default::default()
            },
        }]);
        // key simulates frame acceptance. Use draw to separate layout from delivery in dropped-frame tests.
        if out.ui.is_some() {
            self.page.reset();
        } else {
            self.page.presented();
        }
        out
    }

    fn hit(&self, button: Button) -> Option<Rect> {
        self.page
            .controls
            .hits
            .iter()
            .find(|h| h.0 == button)
            .map(|h| h.1)
    }

    fn press(&mut self, button: Button) -> Pos2 {
        let rect = self
            .hit(button)
            .unwrap_or_else(|| panic!("missing {button:?}"));
        assert!(rect.is_positive(), "invisible {button:?}");
        let pos = rect.center();
        let out = self.draw(vec![Raw::PointerMoved(pos), pointer(pos, true)]);
        assert!(out.request.is_none() && out.import.is_none() && out.cue.is_none());
        pos
    }

    fn click(&mut self, button: Button) -> Output {
        let pos = self.press(button);
        let out = self.draw(vec![pointer(pos, false)]);
        assert_eq!(out.cue, Some(Cue::Click), "{button:?}");
        out
    }
}

#[test]
fn integer_steps_and_effective_liters() {
    let mut d = Driver::sample(Kind::Tank);
    assert!(d.hit(Button::Step(0, 1)).is_none() && d.hit(Button::Step(1, 2)).is_none());
    for (i, range) in [(0, 3..=6), (1, 4..=12)] {
        for n in range {
            let out = d.click(Button::Step(i, n));
            assert!(out.request.is_none() && out.ui.is_none());
            d.idle();
            assert_eq!(d.page.fields[i], n.to_string());
        }
    }
    assert!(d.hit(Button::Step(0, 7)).is_none() && d.hit(Button::Step(1, 13)).is_none());
    assert_eq!(d.page.tank().unwrap().size(), [6, 12, 6]);
    for (i, range) in [(0, 4..=5), (1, 6..=11)] {
        for n in range.rev() {
            let _ = d.click(Button::Step(i, n));
            d.idle();
        }
    }
    let liters = industry::capacity_m3(d.page.tank().unwrap()).unwrap() * 1000.;
    assert!((65778.0..65779.0).contains(&liters));
    assert!(d.hit(Button::Apply(d.page.tank())).is_some());
}

#[test]
fn focus_edit_scroll_and_leave() {
    let mut d = Driver::sample(Kind::Vessel);
    for (shift, field) in [(false, 0), (false, 1), (true, 0)] {
        let out = d.key(Key::F6, shift, egui::Key::F6);
        assert!(out.cue.is_none());
        assert_eq!(d.page.controls.focus, Some(Button::Edit(field)));
    }
    let select_all = Raw::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        },
    };
    let _ = d.draw(vec![select_all.clone(), Raw::Text("7".into())]);
    assert!(d.page.tank().is_none());
    assert!(d
        .page
        .controls
        .hits
        .iter()
        .all(|h| !matches!(h.0, Button::Apply(_))));
    let _ = d.draw(vec![select_all, Raw::Text("4".into())]);
    assert_eq!(d.page.tank().unwrap().diameter, 4);
    d.title = "超长的设备名称".repeat(20);
    d.size = vec2(244., 274.);
    d.idle();
    let cancel = Button::Leave(Panel::None);
    assert!(!d.hit(cancel).unwrap().is_positive());
    let _ = d.key(Key::F6, true, egui::Key::F6);
    d.idle();
    assert!(d.hit(cancel).unwrap().is_positive());
    let out = d.click(cancel);
    assert_eq!(out.ui.unwrap().panel, Panel::None);
    assert!(out.request.is_none() && d.page.selection.is_some());
    assert_eq!(d.page.tank().unwrap().diameter, 4);
    d.page.reset();
    assert!(d.page.selection.is_none());
    d.idle();
    let out = d.key(Key::Tab, false, egui::Key::Tab);
    assert_eq!(out.ui.unwrap().panel, Panel::Inventory);
}

#[test]
fn revision_target_scope_and_blur_drop_old_press() {
    for case in 0..5 {
        let mut d = Driver::sample(Kind::Tank);
        let pos = d.press(Button::Step(0, 3));
        let s = d.sample.as_mut().unwrap();
        match case {
            0 => s.revision += 1,
            1 => s.target = Some((1, 5)),
            2 => s.target = Some((2, 4)),
            3 => s.scope = Scope::default(),
            _ => s.slot += 1,
        }
        let out = d.draw(vec![pointer(pos, false)]);
        assert_eq!(out.error, Some(CommandError::Stale));
        assert!(out.cue.is_none() && out.request.is_none() && d.page.selection.is_none());
    }
    let mut d = Driver::sample(Kind::Tank);
    let pos = d.press(Button::Step(0, 3));
    let _ = d.game.focus(false);
    let mut raw = RawInput {
        focused: false,
        events: vec![pointer(pos, false)],
        ..Default::default()
    };
    assert!(!d.page.prepare(d.sample.clone(), &mut raw));
    assert!(raw.events.is_empty() && d.page.selection.is_none());
}

#[test]
fn leave_only_proposes_a_destination_and_keeps_pending_import() {
    let mut d = Driver::sample(Kind::Column);
    let import = d.click(Button::Import).import.unwrap();
    let pending = d.page.pending.unwrap();
    for (key, panel) in [(Key::Escape, Panel::None), (Key::Tab, Panel::Inventory)] {
        assert!(d.page.intent(&tap(&mut d.game, key, false)));
        let out = d.draw(vec![]);
        assert_eq!(out.ui.unwrap().panel, panel);
        d.page.discard_unpresented(false);
        assert_eq!(d.page.pending, Some(pending));
        assert_eq!(d.page.selection, d.sample);
        d.idle();
    }
    let reply = import.failed(std::io::Error::other("模拟读取失败"));
    assert!(matches!(
        reply.dispatch(&mut d.page, &mut d.game),
        Err(ImportError::File(_))
    ));
    assert!(
        d.page.pending.is_none() && d.page.notice.contains("模拟读取失败"),
        "Read failure did not clear pending state and notify the player"
    );
}

#[test]
fn dropped_press_and_queued_enter_do_not_pair_or_replay() {
    let mut d = Driver::sample(Kind::Column);
    let pos = d.press(Button::Import);
    d.page.discard_unpresented(false);
    let release = d.draw(vec![pointer(pos, false)]);
    assert!(release.import.is_none() && release.cue.is_none());
    d.idle();
    let _ = d.key(Key::F6, false, egui::Key::F6);
    assert_eq!(d.page.controls.focus, Some(Button::Import));
    assert!(d.page.intent(&tap(&mut d.game, Key::Enter, false)));
    assert!(d.page.intent(&tap(&mut d.game, Key::Escape, false)));
    let leave = d.draw(vec![]);
    assert!(leave.import.is_none() && leave.ui.unwrap().panel == Panel::None);
    d.page.discard_unpresented(false);
    d.idle();
    // The next Enter batch still targets the previously presented import button.
    assert!(d.page.intent(&tap(&mut d.game, Key::Enter, false)));
    let first = d.draw(vec![]).import.unwrap();
    d.page.discard_unpresented(true);
    d.idle();
    let retry = d.click(Button::Import).import.unwrap();
    let stale = first.failed(std::io::Error::other("过期"));
    assert!(matches!(
        stale.dispatch(&mut d.page, &mut d.game),
        Err(ImportError::Build(CommandError::Stale))
    ));
    assert!(d.page.pending.is_some());
    let result = retry.failed(std::io::Error::other("新请求"));
    assert!(matches!(
        result.dispatch(&mut d.page, &mut d.game),
        Err(ImportError::File(_))
    ));
    assert!(
        d.page.pending.is_none() && d.page.notice.contains("新请求"),
        "New request state was not restored"
    );
}

#[test]
fn tower_import_failure_retry_and_late_result() {
    for kind in [Kind::Column, Kind::RefluxColumn] {
        let mut d = Driver::sample(kind);
        assert!(d.hit(Button::Apply(None)).is_none());
        assert!(
            controls::structure(None).contains("尚无"),
            "Missing empty structure hint"
        );
        let pending = d.click(Button::Import).import.unwrap();
        d.idle();
        assert!(d.hit(Button::Import).is_none());
        fs::write(&d.paths.column_design, b"{}").unwrap();
        let reply = pending.read(&d.paths);
        assert!(matches!(
            reply.dispatch(&mut d.page, &mut d.game),
            Err(ImportError::File(_))
        ));
        assert!(d.page.notice.contains("保留"), "Missing retention notice");
        d.idle();
        let old = d.click(Button::Import).import.unwrap();
        d.page.reset();
        let design = ColumnDesign::default();
        let text = controls::structure(Some(&design));
        assert!(
            text.contains("塔高 8") && text.contains("6 块") && text.contains("进料板 3"),
            "Wrong column geometry or feed stage"
        );
        d.sample.as_mut().unwrap().column = Some(design.clone());
        d.idle();
        assert!(d.hit(Button::Apply(None)).is_some());
        let retry = d.click(Button::Import).import.unwrap();
        let stale = old.read(&d.paths).dispatch(&mut d.page, &mut d.game);
        assert!(matches!(
            stale,
            Err(ImportError::Build(CommandError::Stale))
        ));
        assert!(d.page.pending.is_some());
        let err = retry.read(&d.paths).dispatch(&mut d.page, &mut d.game);
        assert!(matches!(err, Err(ImportError::File(_))));
        assert_eq!(d.page.selection.as_ref().unwrap().column, Some(design));
    }
}
