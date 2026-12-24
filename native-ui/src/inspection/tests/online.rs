//! Run separately with a live TLS Controller and only virtual keys, camera motion and egui pointer events.
use super::*;
use exa_native_client::{input::Capture, inventory::Shortcut, Command, Flow};
use exa_protocol::GameMode;
use std::{
    thread,
    time::{Duration, Instant},
};

mod assembly;
mod circuit;
mod column;
mod design;
mod flow;
mod paired;
mod pipe;
mod reflux;
mod thermal;
mod units;
mod valve;

fn edit_number(d: &mut Driver, value: &str) {
    d.idle();
    for _ in 0..d.page.controls.hits.len() {
        let out = d.key(Key::Tab, false, egui::Key::Tab);
        if let Some(next) = out.ui {
            assert_eq!(next, ui(Focus::Text));
            let _ = d.page.set_ui(&mut d.game, next);
            break;
        }
    }
    assert!(d.page.editing);
    d.idle();
    let select = Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    let _ = d.draw(vec![select, Event::Text(value.into())]);
    assert_eq!(d.page.number.as_deref(), Some(value));
    let next = d.key(Key::Tab, false, egui::Key::Tab).ui.unwrap();
    assert_eq!(next, ui(Focus::Control));
    let _ = d.page.set_ui(&mut d.game, next);
    d.process("写入草稿");
}

fn wait(g: &mut Controller, ready: impl Fn(&Controller) -> bool) {
    let until = Instant::now() + Duration::from_secs(45);
    loop {
        let _ = g.tick(0.);
        if ready(g) {
            return;
        }
        let f = g.frame();
        assert!(
            Instant::now() < until && !matches!(f.flow, Flow::Home | Flow::Exited),
            "Session wait failed: {f:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

// Allow six server steps after equipment edits. Wait for publication without resending requests.
fn after_edit(g: &mut Controller) {
    let tick = |g: &Controller| g.frame().world.online().unwrap().tick().unwrap();
    let end = tick(g) + 7;
    wait(g, |g| tick(g) >= end);
}

fn press(g: &mut Controller, b: input::Button) -> controller::Effects<'static> {
    let out = g.event(input::Event::Button(b, Edge::Press), false);
    let _ = g.event(input::Event::Button(b, Edge::Release), false);
    out
}

fn aim(g: &mut Controller, point: [f32; 3]) {
    let camera = g.camera().unwrap();
    let [x, y, z]: [f32; 3] = std::array::from_fn(|i| point[i] - camera.eye[i]);
    let dx = f64::from(x.atan2(-z) - camera.view.yaw) / 0.0025;
    let dy = f64::from(camera.view.pitch - y.atan2(x.hypot(z))) / 0.0025;
    let _ = g.event(input::Event::Motion { dx, dy }, false);
}

fn place(g: &mut Controller, kind: Kind) {
    let slot = g
        .frame()
        .world
        .inventory
        .slots
        .iter()
        .position(|v| {
            v.as_ref()
                .is_some_and(|item| item.item_id == kind.item_id())
        })
        .unwrap() as u8;
    let _ = press(g, input::Button::Left);
    assert_eq!(g.capture(), Capture::Captured);
    assert_eq!(tap(g, Key::Digit(slot + 1), false).dispatch, Some(Ok(())));
    wait(g, |g| g.frame().world.inventory.selected == slot);
    let [x, y, z] = g.frame().world.body.position.map(f32::floor);
    for r in [2., -2., 3., -3.] {
        for t in [-1., 0., 1., -2.] {
            for [a, b] in [[r, t], [t, r]] {
                aim(g, [x + a + 0.5, y, z + b + 0.5]);
                let Some(preview) = g.industry().unwrap().preview else {
                    continue;
                };
                let origin = preview.device.origin;
                if preview.blocked.is_some() || origin[1] != y as i32 {
                    continue;
                }
                assert_eq!(preview.device.kind, kind);
                assert_eq!(press(g, input::Button::Right).dispatch, Some(Ok(())));
                wait(g, |g| {
                    g.frame()
                        .world
                        .terrain
                        .equipment
                        .values()
                        .any(|d| d.origin == origin && d.kind == kind)
                });
                after_edit(g);
                aim(g, origin.map(|n| n as f32 + 0.5));
                let intent = tap(g, Key::E, false).intent.unwrap();
                let Some(Shortcut::Inspect { id, revision }) = intent.inventory else {
                    panic!("no equipment hit")
                };
                let _ = g.open_inspection(&intent).unwrap();
                let _ = g.set_ui(ui(Focus::Control));
                let d = g.inspection().unwrap().device;
                assert_eq!(
                    (d.id, d.revision, d.kind, d.origin),
                    (id, revision, kind, origin)
                );
                assert_eq!(g.capture(), Capture::Free);
                return;
            }
        }
    }
    panic!("no nearby buildable site");
}

impl Driver {
    fn click(&mut self, button: &Button<()>) -> Output {
        let pos = self.pos(button);
        let down = self.draw(pointer(pos, true));
        assert!(down.cue.is_none() && down.request.is_none());
        let up = self.draw(pointer(pos, false));
        assert_eq!(up.cue, Some(Cue::Click));
        up
    }

    fn process(&mut self, label: &str) {
        self.idle();
        let key = self
            .page
            .controls
            .hits
            .iter()
            .find(|h| matches!(&h.0, Button::Process(name, _) if *name == label))
            .expect("Missing process control")
            .0
            .clone();
        let out = self.click(&key);
        assert!(out.ui.is_none());
        out.request
            .unwrap()
            .dispatch(&mut self.page, &mut self.game)
            .unwrap();
    }
}

#[test]
#[ignore = "requires a fresh EXA_HOST_TEST_DIR sandbox and IPv4 TLS QUIC single-player server"]
fn sandbox_inspection_click_and_readback() {
    let mut d = Driver::new(true);
    let g = &mut d.game;
    let _ = g.menu_presented();
    let _ = g.menu_presented();
    wait(g, |g| {
        let f = g.frame();
        f.flow == Flow::World && f.local_running && f.connected && f.world.body.grounded
    });
    assert_eq!(g.frame().world.calendar.unwrap().0, GameMode::Sandbox);
    let kit = Command::Chat("/industry kit".into());
    assert_eq!(g.dispatch(g.frame().scope, kit).dispatch, Some(Ok(())));
    wait(g, |g| g.industry().unwrap().selected == Some(Kind::Tank));
    place(g, Kind::Pump);
    let t = g.inspection_target().unwrap();
    assert!(!g.inspection().unwrap().device.enabled);
    d.idle();
    let _ = d.key(Key::Tab, true, egui::Key::Tab);
    assert_eq!(d.page.controls.focus, Some(Button::Details));
    let _ = d.key(Key::Tab, false, egui::Key::Tab);
    assert_eq!(d.page.controls.focus, Some(Button::Close));
    let _ = d.key(Key::PageDown, false, egui::Key::PageDown);
    let _ = d.key(Key::PageUp, false, egui::Key::PageUp);
    d.process("启动泵");
    let goal = model::Change::Pump(true);
    assert_eq!(
        d.game.inspection().unwrap().feedback,
        &Feedback::Sent(goal.clone())
    );
    d.idle();
    assert!(!d
        .page
        .controls
        .hits
        .iter()
        .any(|h| matches!(h.0, Button::Process(..))));
    wait(&mut d.game, |g| !g.inspection().unwrap().busy());
    let p = d.game.inspection().unwrap();
    assert_eq!(p.feedback, &Feedback::Confirmed(goal));
    assert!(p.device.enabled && p.device.revision > t.revision && p.device.id == t.id);
    eprintln!(
        "pump #{} confirmed running, revision {} to {}",
        t.id, t.revision, p.device.revision
    );
    let revision = p.device.revision;
    let reversed = !p.device.pump_reversed;
    after_edit(&mut d.game);
    d.idle();
    d.process("反转泵向");
    let change = model::Change::Reverse(reversed);
    assert_eq!(
        d.game.inspection().unwrap().feedback,
        &Feedback::Sent(change.clone())
    );
    d.idle();
    wait(&mut d.game, |g| !g.inspection().unwrap().busy());
    let p = d.game.inspection().unwrap();
    assert_eq!(p.feedback, &Feedback::Confirmed(change));
    assert_eq!(p.device.id, t.id);
    assert!(p.device.revision > revision && p.device.enabled);
    assert_eq!(p.device.pump_reversed, reversed);
    assert_eq!(p.device, &d.game.frame().world.terrain.equipment[&t.id]);
    eprintln!(
        "pump #{} still running, reversed {reversed}, revision {revision} to {}",
        t.id, p.device.revision
    );
    d.idle();
    let old = d.game.inspection().unwrap().toggle_pump().unwrap();
    let stale = d.click(&Button::Process("停止泵", old)).request.unwrap();
    d.idle();
    assert_eq!(
        stale.dispatch(&mut d.page, &mut d.game),
        Err(CommandError::Stale)
    );
    assert!(d.game.inspection().unwrap().device.enabled);
    let out = d.click(&Button::Close);
    assert_eq!(out.ui, Some(controller::Ui::default()));
    let _ = d.page.set_ui(&mut d.game, out.ui.unwrap());
    assert!(d.game.inspection().is_none());

    after_edit(&mut d.game);
    place(&mut d.game, Kind::HeatExchanger);
    d.idle();
    d.process("手动换热");
    let p = d.game.inspection().unwrap();
    assert_eq!(p.draft.unwrap().settings.mode, Mode::Manual);
    assert_eq!(p.feedback, &Feedback::Idle);
    edit_number(&mut d, "25");
    let p = d.game.inspection().unwrap();
    assert_eq!(p.draft.unwrap().settings.duty_fraction, 0.25);
    assert_eq!(p.device.thermal.as_ref().unwrap().mode, Mode::Off);
    d.process("应用热控设定");
    let goal = model::Change::Thermal(d.game.inspection().unwrap().draft.unwrap().settings.clone());
    assert_eq!(
        d.game.inspection().unwrap().feedback,
        &Feedback::Sent(goal.clone())
    );
    wait(&mut d.game, |g| !g.inspection().unwrap().busy());
    assert_eq!(
        d.game.inspection().unwrap().feedback,
        &Feedback::Confirmed(goal)
    );
    eprintln!("exchanger confirmed at manual 25%");
    d.idle();
    d.process("检查换热单元结构");
    assert_eq!(d.game.inspection().unwrap().assembly, Assembly::Waiting);
    wait(&mut d.game, |g| {
        matches!(g.inspection().unwrap().assembly, Assembly::Report(_))
    });
    let Assembly::Report(r) = d.game.inspection().unwrap().assembly else {
        unreachable!()
    };
    assert_eq!(r.status, AssemblyStatus::Incomplete);
    assert_eq!(r.lines.len(), 4);
    eprintln!(
        "exchanger report request {}, master {}, lines {}",
        r.request_id,
        r.master_id,
        r.lines.len()
    );
    d.idle();
    let out = d.key(Key::Escape, false, egui::Key::Escape);
    let _ = d.page.set_ui(&mut d.game, out.ui.unwrap());
    assert!(d.game.inspection().is_none());
    let _ = d.game.request_exit();
    wait(&mut d.game, |g| {
        g.frame().flow == Flow::Exited && !g.frame().shutdown_pending
    });
    let f = d.game.frame();
    assert!(!f.local_error && !f.local_running);
    eprintln!(
        "exit {:?}, local server running {}",
        f.flow, f.local_running
    );
}
