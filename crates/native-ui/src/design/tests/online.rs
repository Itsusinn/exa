//! Run exclusively. Single-player allocates IPv4 loopback ports and temporary TLS certificates.
use super::*;
use exa_native_client::{
    input::{Button as Mouse, Capture, Event as Input, Key as Physical},
    Command, Flow,
};
use exa_protocol::GameMode;
use std::{
    thread,
    time::{Duration, Instant},
};

mod profile_check;

struct Driver {
    shapes: Vec<egui::epaint::ClippedShape>,
    game: Controller,
    ctx: Context,
    hud: hud::Hud,
    menu: Menu,
    settings: Settings,
    paths: Paths,
    page: Designer,
}

#[track_caller]
fn wait(g: &mut Controller, done: impl Fn(&Controller) -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let _ = g.tick(0.);
        if done(g) {
            return;
        }
        let f = g.frame();
        assert!(
            Instant::now() < end && !matches!(f.flow, Flow::Home | Flow::Exited),
            "Session wait failed: {f:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn tap(g: &mut Controller, key: Physical) -> Intent<'static> {
    let event = |edge| Input::Key {
        physical: key,
        logical: key,
        edge,
        modifiers: Default::default(),
    };
    let intent = g.event(event(Edge::Press), false).intent.unwrap();
    let _ = g.event(event(Edge::Release), true);
    intent
}

impl Driver {
    fn start() -> Self {
        assert!(std::env::var_os("EXA_HOST_TEST_DIR").is_some());
        let dir = directory();
        let start = Startup::resolve(["--singleplayer"], &dir, Some(&dir), |key| match key {
            "EXA_SAVE_PATH" => Some(dir.join("world.bin").into_os_string()),
            "EXA_COLUMN_DESIGN_PATH" => Some(dir.join("塔体.json").into_os_string()),
            _ => None,
        })
        .unwrap();
        let (mut game, file) =
            Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
        assert!(game.set_identity_path(dir.join("id")));
        let _ = game.focus(true);
        let _ = game.menu_presented();
        let _ = game.menu_presented();
        wait(&mut game, |g| {
            let f = g.frame();
            f.flow == Flow::World && f.connected && f.local_running && f.world.body.grounded
        });
        assert_eq!(game.frame().world.calendar.unwrap().0, GameMode::Sandbox);
        let _ = game.dispatch(game.frame().scope, Command::Chat("/fly".into()));
        wait(&mut game, |g| g.frame().world.flying);
        // Wait all 15 sandbox cooldown steps before requesting teleport.
        let tick = |g: &Controller| g.frame().world.online().unwrap().tick().unwrap();
        let next = tick(&game) + 16;
        wait(&mut game, |g| tick(g) >= next);
        let y = game.frame().world.body.position[1];
        let _ = game.dispatch(game.frame().scope, Command::Chat("/tp ~ ~36 ~".into()));
        wait(&mut game, |g| g.frame().world.body.position[1] > y + 34.);
        eprintln!(
            "sandbox flight position {:?}",
            game.frame().world.body.position
        );
        let ctx = Context::default();
        theme::style(&ctx);
        Self {
            shapes: Vec::new(),
            ctx,
            game,
            hud: hud::Hud::default(),
            menu: Menu::new(&start, &file.values),
            settings: file.values,
            paths: start.paths,
            page: Designer::default(),
        }
    }

    fn open(&mut self) {
        let g = &mut self.game;
        let _ = g.event(Input::Button(Mouse::Left, Edge::Press), false);
        let _ = g.event(Input::Button(Mouse::Left, Edge::Release), false);
        assert_eq!(g.capture(), Capture::Captured);
        let intent = tap(g, Physical::J);
        assert_eq!(intent.command, input::Command::Open(Panel::Design));
        let _ = g.open_design(&intent).unwrap();
        let _ = g.set_ui(controller::Ui {
            panel: Panel::Design,
            focus: input::Focus::Control,
            ..Default::default()
        });
        assert_eq!(g.capture(), Capture::Free);
        self.idle();
    }

    fn draw(&mut self, events: Vec<Event>) -> Output {
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1240., 1050.))),
            events,
            focused: true,
            ..Default::default()
        };
        let f = self.game.frame();
        self.menu.sync(&f);
        let mut pass = self.page.begin(&self.game, &self.paths, &mut raw, true);
        let view = hud::View::new(&self.game, Panel::Design, &self.settings);
        let mut overlay = self.hud.begin(&self.ctx, &f, &mut raw, view);
        let mut out = self.menu.run_with(&self.ctx, raw, &f, |ui| {
            let area = overlay.show(ui).unwrap();
            assert!(area.top() > 0.);
            pass.show(ui, area);
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("Check repeated layout");
            }
        });
        let passes = out.full.platform_output.num_completed_passes;
        self.shapes = std::mem::take(&mut out.full.shapes);
        out.full.drop_without_applying_deltas();
        assert!(!out.consumed && out.cue.is_none());
        assert_eq!(passes, 2);
        let hud = overlay.finish(&self.ctx);
        assert!(!hud.consumed && hud.cue.is_none());
        let out = pass.finish(&self.ctx);
        assert!(out.consumed && out.error.is_none());
        assert_eq!(out.scope, f.scope);
        out
    }

    fn idle(&mut self) {
        let out = self.draw(vec![]);
        assert!(out.cue.is_none() && out.request.is_none() && out.ui.is_none());
    }

    fn press(&mut self, b: Button) -> Pos2 {
        let p = hit(&self.page, b).center();
        let out = self.draw(vec![Event::PointerMoved(p), pointer(p, true)]);
        assert!(out.cue.is_none() && out.request.is_none());
        p
    }

    fn click(&mut self, b: Button) -> Request {
        let p = self.press(b);
        let out = self.draw(vec![pointer(p, false)]);
        assert_eq!(out.cue, Some(Cue::Click), "{b:?}");
        out.request.unwrap()
    }

    fn run(&mut self, b: Button, expected: Operation) {
        let request = self.click(b);
        assert_eq!(request.operation(), expected);
        let task = request
            .dispatch(&mut self.page, &mut self.game, &self.paths)
            .unwrap();
        assert!(task.is_none());
        self.idle();
    }

    fn start_file(&mut self, b: Button) -> FileTask {
        let request = self.click(b);
        let task = request
            .dispatch(&mut self.page, &mut self.game, &self.paths)
            .unwrap()
            .unwrap();
        self.idle();
        assert!(self
            .page
            .controls
            .hits
            .iter()
            .all(|h| !matches!(h.0, Button::Save | Button::Import)));
        task
    }

    fn deliver(&mut self, reply: FileReply) -> Result<(), Error> {
        self.idle();
        reply.dispatch(&mut self.page, &mut self.game, &self.paths)
    }

    fn background(&mut self, b: Button) -> FileReply {
        let task = self.start_file(b);
        let worker = thread::spawn(move || task.run());
        self.idle();
        // Only the test driver synchronizes background results between complete frames.
        worker.join().unwrap()
    }

    fn edit_and_restore(&mut self) {
        let saved = self.game.design().unwrap().draft().clone();
        let mut other = saved.clone();
        other.spec.trays = 12;
        for draft in [other, saved] {
            let action = self.game.design().unwrap().edit(draft).unwrap();
            self.game.apply_design(action).unwrap();
        }
    }

    fn leave(&mut self, keypress: Option<Physical>) -> controller::Ui {
        let out = if let Some(physical) = keypress {
            assert!(self.page.intent(&tap(&mut self.game, physical)));
            let logical = match physical {
                Physical::Escape => Key::Escape,
                Physical::Tab => Key::Tab,
                _ => unreachable!(),
            };
            self.draw(vec![key(logical, egui::Modifiers::default())])
        } else {
            let pos = self.press(Button::Leave(Panel::None));
            self.draw(vec![pointer(pos, false)])
        };
        assert!(out.request.is_none());
        assert_eq!(out.cue, Some(Cue::Click));
        let ui = out.ui.unwrap();
        let target = if keypress == Some(Physical::Tab) {
            Panel::Inventory
        } else {
            Panel::None
        };
        assert_eq!(ui.panel, target);
        ui
    }

    fn discard_leaves(&mut self) {
        let revision = self.game.design().unwrap().revision();
        let fields = self.page.fields.clone();
        let pending = self.page.pending.is_some();
        for source in [None, Some(Physical::Escape), Some(Physical::Tab)] {
            // The host skipped presentation and navigation on release. Redraw cannot replay navigation or click sound.
            let _ = self.leave(source);
            self.page.discard_unpresented();
            self.idle();
            assert_eq!(self.game.design().unwrap().revision(), revision);
            assert_eq!(
                self.page.fields, fields,
                "Discarded navigation changed input for {source:?}"
            );
            assert_eq!(
                self.page.pending.is_some(),
                pending,
                "Discarded navigation changed the pending task for {source:?}"
            );
        }
    }

    fn resume_partial_pressure(&mut self) {
        let pressure = Button::Field(2);
        let p = self.press(pressure);
        let _ = self.draw(vec![pointer(p, false)]);
        let out = self.draw(replace("400."));
        assert!(out.request.is_none());
        assert_eq!(self.page.fields.as_ref().unwrap().0[2], "400.");
        self.discard_leaves();

        let p = self.press(pressure);
        let _ = self.draw(vec![pointer(p, false)]);
        let out = self.draw(vec![
            key(Key::End, egui::Modifiers::default()),
            Event::Text("0".into()),
        ]);
        assert!(out.request.is_none());
        assert_eq!(self.page.fields.as_ref().unwrap().0[2], "400.0");
        self.idle();
        hit(&self.page, Button::Save);
    }

    fn discarded_edit(&mut self) {
        let before = self.game.design().unwrap().draft().clone();
        let old = self.click(Button::Step(8, true));
        assert_eq!(old.operation(), Operation::Edit);
        self.idle();
        assert_eq!(self.page.fields, Some(Fields::from(&before)));
        assert_eq!(self.game.design().unwrap().draft(), &before);
        for button in [
            Button::Save,
            Button::Calculate,
            Button::Apply,
            Button::Import,
        ] {
            hit(&self.page, button);
        }
        assert!(matches!(
            old.dispatch(&mut self.page, &mut self.game, &self.paths),
            Err(Error::Command(CommandError::Stale))
        ));
        assert!(!self.paths.column_design.exists());
        assert!(self.game.design().unwrap().submitted.is_none());
        self.idle();
    }

    fn stale_files(&mut self) {
        let path = self.paths.column_design.clone();
        let scope = self.game.frame().scope;
        let discarded = self.click(Button::Save);
        self.page.discard_unpresented();
        assert!(matches!(
            discarded.dispatch(&mut self.page, &mut self.game, &self.paths),
            Err(Error::Command(CommandError::Stale))
        ));
        assert!(self.page.pending.is_none() && !path.exists());
        self.idle();
        for b in [Button::Save, Button::Import] {
            let p = self.press(b);
            self.edit_and_restore();
            assert_eq!(scope, self.game.frame().scope);
            let out = self.draw(vec![pointer(p, false)]);
            assert!(out.request.is_none() && out.cue.is_none());
            self.idle();
            let old = self.click(b);
            self.edit_and_restore();
            assert!(matches!(
                old.dispatch(&mut self.page, &mut self.game, &self.paths),
                Err(Error::Command(CommandError::Stale))
            ));
            assert!(!path.exists());
            self.idle();
        }
        let old = self.click(Button::Save);
        let mut changed = self.paths.clone();
        changed.column_design.set_file_name("目标变化.json");
        assert!(matches!(
            old.dispatch(&mut self.page, &mut self.game, &changed),
            Err(Error::Command(CommandError::Stale))
        ));
        assert!(!path.exists() && !changed.column_design.exists());
    }

    fn late_imports(&mut self) {
        let before = self.game.design().unwrap().draft().clone();
        let old = self.background(Button::Import);
        self.edit_and_restore();
        assert!(matches!(
            self.deliver(old),
            Err(Error::Command(CommandError::Stale))
        ));
        self.idle();

        for restore in [false, true] {
            let old = self.background(Button::Import);
            let field = Button::Field(0);
            let p = self.press(field);
            let out = self.draw(vec![pointer(p, false)]);
            assert!(out.request.is_none());
            let out = self.draw(replace("0"));
            assert!(out.request.is_none());
            assert_eq!(self.page.fields.as_ref().unwrap().0[0], "0");
            if restore {
                let out = self.draw(replace(&before.spec.trays.to_string()));
                assert!(out.request.is_none());
            }
            assert!(matches!(
                self.deliver(old),
                Err(Error::Command(CommandError::Stale))
            ));
            assert_eq!(self.game.design().unwrap().draft(), &before);
            if !restore {
                assert_eq!(self.page.fields.as_ref().unwrap().0[0], "0");
                let out = self.draw(replace(&before.spec.trays.to_string()));
                assert!(out.request.is_none());
            }
            self.idle();
        }

        let failed = self
            .start_file(Button::Save)
            .ticket()
            .failed(io::Error::other("旧页保存失败"));
        self.reopen();
        let old = self.background(Button::Import);
        self.reopen();
        let new = self.background(Button::Import);
        assert!(
            failed.error().unwrap().to_string() == "旧页保存失败",
            "Stale save error was lost"
        );
        assert!(old.error().is_none() && new.error().is_none());
        for reply in [failed, old] {
            assert!(matches!(
                self.deliver(reply),
                Err(Error::Command(CommandError::Stale))
            ));
            assert!(self.page.pending.is_some() && self.page.notice.is_empty());
            assert_eq!(self.game.design().unwrap().draft(), &before);
        }
        self.deliver(new).unwrap();
        self.idle();
    }

    fn reopen(&mut self) {
        let _ = self.game.focus(false);
        self.page.reset();
        let _ = self.game.focus(true);
        self.open();
    }
}

#[test]
#[ignore = "requires exclusive local TLS QUIC and a fresh EXA_HOST_TEST_DIR"]
fn sandbox_j_calculate_file_and_build() {
    let mut d = Driver::start();
    let bag = d.game.frame().world.inventory.slots.clone();
    let equipment = d.game.frame().world.equipment_revision;
    d.open();
    d.discarded_edit();
    d.stale_files();
    d.run(Button::Calculate, Operation::Calculate);
    assert!(d.game.design().unwrap().report.pending());
    // Cancel the newly queued task without advancing the client.
    d.run(Button::Cancel, Operation::Cancel);
    assert!(d.game.design().unwrap().report.result.is_none());
    wait(&mut d.game, |g| {
        g.design().unwrap().report.phase != Phase::WaitingForCancel
    });
    for attempt in 0..20 {
        d.idle();
        d.run(Button::Calculate, Operation::Calculate);
        wait(&mut d.game, |g| !g.design().unwrap().report.pending());
        let v = d.game.design().unwrap();
        if v.report.phase != Phase::Rejected {
            break;
        }
        assert!(
            attempt < 19 && v.report.message.contains("忙"),
            "Missing busy status or retry limit exceeded"
        );
        thread::sleep(Duration::from_millis(50));
    }
    let v = d.game.design().unwrap();
    eprintln!("live design receipt {:?}", v.report);
    assert_eq!(v.report.phase, Phase::Completed);
    let result = profile::published(&v.report).unwrap().clone();
    assert_eq!(result.spec, ColumnDesign::default().spec);
    assert_eq!(result.stages.len(), 7);
    assert!(result.distillate_butane_fraction > 0.5 && result.bottoms_butane_fraction < 0.5);
    assert!(result.condenser_duty_w > 0. && result.reboiler_duty_w > 0.);
    assert!(result.max_component_residual_mol_s < 1e-6 && result.max_energy_residual_w < 0.1);
    d.idle();
    d.run(Button::Step(8, true), Operation::Edit);
    assert!(!d.game.design().unwrap().report.outdated);
    d.run(Button::Step(6, true), Operation::Edit);
    let v = d.game.design().unwrap();
    assert!(v.report.outdated && v.report.result == Some(&result));
    let saved = v.draft().clone();
    let path = d.paths.column_design.clone();
    let failed = d
        .start_file(Button::Save)
        .ticket()
        .failed(io::Error::other("测试启动失败"));
    assert!(matches!(d.deliver(failed), Err(Error::File(_))));
    d.idle();
    let save = d.start_file(Button::Save);
    assert!(!path.exists());
    let worker = thread::spawn(move || save.run());
    d.idle();
    // Drop a redraw after accepting the save. The accepted file task must still deliver its result.
    d.page.discard_unpresented();
    d.idle();
    d.discard_leaves();
    let saved_reply = worker.join().unwrap();
    assert!(saved_reply.error().is_none());
    d.deliver(saved_reply).unwrap();
    assert_eq!(design::read(&d.paths).unwrap(), saved);
    d.idle();
    d.resume_partial_pressure();
    let frozen = d.start_file(Button::Save);
    d.run(Button::Step(8, true), Operation::Edit);
    let reply = thread::spawn(move || frozen.run()).join().unwrap();
    assert!(matches!(
        d.deliver(reply),
        Err(Error::Command(CommandError::Stale))
    ));
    assert_eq!(design::read(&d.paths).unwrap(), saved);
    d.idle();
    d.late_imports();
    assert_eq!(d.game.design().unwrap().draft(), &saved);
    fs::write(&path, b"{}").unwrap();
    let import = d.background(Button::Import);
    assert_eq!(import.error().unwrap().kind(), io::ErrorKind::InvalidData);
    assert!(matches!(d.deliver(import), Err(Error::File(_))));
    assert_eq!(d.game.design().unwrap().draft(), &saved);
    d.idle();
    d.run(Button::Apply, Operation::Apply);
    d.run(Button::Step(8, true), Operation::Edit);
    assert_eq!(d.game.industry().unwrap().column, Some(&saved));
    assert_eq!(d.game.frame().world.inventory.slots, bag);
    assert_eq!(d.game.frame().world.equipment_revision, equipment);
    let old = d.click(Button::Save);
    let _ = d.game.focus(false);
    d.page.reset();
    assert!(old.dispatch(&mut d.page, &mut d.game, &d.paths).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"{}");
    let _ = d.game.focus(true);
    d.open();
    assert!(d.game.design().unwrap().report.result.is_none());
    for source in [None, Some(Physical::Escape), Some(Physical::Tab)] {
        let reply = d.background(Button::Save);
        assert!(reply.error().is_none());
        let next = d.leave(source);
        assert!(d.page.pending.is_some());
        // Simulate host presentation, change pages and release the designer.
        let _ = d.game.set_ui(next);
        d.page.reset();
        assert!(d.game.design().is_none() && d.page.pending.is_none());
        assert!(matches!(
            reply.dispatch(&mut d.page, &mut d.game, &d.paths),
            Err(Error::Command(CommandError::Stale))
        ));
        if next.panel == Panel::None {
            d.open();
        }
    }
    let _ = d.game.request_exit();
    wait(&mut d.game, |g| {
        g.frame().flow == Flow::Exited && !g.frame().shutdown_pending
    });
    assert!(!d.game.frame().local_error);
    assert!(d.paths.world(false).is_file());
}
