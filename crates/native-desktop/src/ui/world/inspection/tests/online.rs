//! Run separately. Route menu, chat, construction, E and instruments through desktop input and presentation.
use super::*;
use exa_native_client::{
    inspection::{Change, Feedback},
    Flow,
};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, MouseButton},
    keyboard::ModifiersState,
};

fn wait(d: &mut Driver, ready: impl Fn(&Controller) -> bool) {
    let until = Instant::now() + Duration::from_secs(45);
    loop {
        let c = &mut d.controls;
        c.tick_world(0., &Forbidden);
        let f = c.game.frame();
        assert!(!f.local_error, "Session check failed: {:?}", f);
        if ready(&c.game) {
            return;
        }
        assert!(
            Instant::now() < until && !matches!(f.flow, Flow::Home | Flow::Exited),
            "Session wait failed: {f:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn point(d: &mut Driver, x: f32, y: f32) {
    d.window(WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(f64::from(x), f64::from(y)),
    });
}

fn capture(d: &mut Driver) {
    d.idle();
    point(d, 510., 320.);
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Captured);
}

fn button(d: &mut Driver, button: MouseButton, state: ElementState) {
    d.window(WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        button,
        state,
    });
}

fn aim(d: &mut Driver, point: [f32; 3]) {
    let c = &mut d.controls;
    let camera = c.game.camera().unwrap();
    let [x, y, z]: [f32; 3] = std::array::from_fn(|i| point[i] - camera.eye[i]);
    let dx = f64::from(x.atan2(-z) - camera.view.yaw) / 0.0025;
    let dy = f64::from(camera.view.pitch - y.atan2(x.hypot(z))) / 0.0025;
    c.translated(Event::Motion { dx, dy }, c.ui.consumes(), false, &Forbidden);
}

fn advance(d: &mut Driver) {
    let tick = |g: &Controller| g.frame().world.online().unwrap().tick().unwrap();
    let start = tick(&d.controls.game);
    wait(d, |g| tick(g) >= start + 7);
    eprintln!(
        "Device edit interval elapsed, authoritative tick {start} to {}",
        tick(&d.controls.game)
    );
}

fn place_pump(d: &mut Driver) -> u64 {
    capture(d);
    let slot = d
        .controls
        .game
        .frame()
        .world
        .inventory
        .slots
        .iter()
        .position(|v| v.as_ref().is_some_and(|i| i.item_id == "exa:pump"))
        .unwrap();
    assert!(slot < 9);
    d.tap(Key::Digit(slot as u8 + 1));
    wait(d, |g| {
        g.industry().is_some_and(|b| b.slot() as usize == slot)
    });
    let [x, y, z] = d.controls.game.frame().world.body.position.map(f32::floor);
    for r in [2., -2., 3., -3.] {
        for t in [-1., 0., 1., -2.] {
            for [a, b] in [[r, t], [t, r]] {
                aim(d, [x + a + 0.5, y, z + b + 0.5]);
                let Some(p) = d.controls.game.industry().unwrap().preview else {
                    continue;
                };
                let origin = p.device.origin;
                if p.blocked.is_some() || origin[1] != y as i32 {
                    continue;
                }
                assert_eq!(p.device.kind.item_id(), "exa:pump");
                button(d, MouseButton::Right, ElementState::Pressed);
                button(d, MouseButton::Right, ElementState::Released);
                wait(d, |g| {
                    g.frame()
                        .world
                        .terrain
                        .equipment
                        .values()
                        .any(|e| e.origin == origin && e.kind == p.device.kind)
                });
                advance(d);
                aim(d, origin.map(|n| n as f32 + 0.5));
                let pump = d.controls.game.industry().unwrap().target.unwrap();
                assert_eq!(pump.origin, origin);
                assert!(!pump.enabled);
                return pump.id;
            }
        }
    }
    panic!("No valid pump site near spawn");
}

fn open(d: &mut Driver, id: u64) -> Target {
    let out = d.layout();
    assert!(
        label(&out, "E 查看").is_some(),
        "Missing inspection shortcut"
    );
    d.finish(out);
    key(d, Key::E, true);
    assert_eq!(d.controls.game.capture(), Capture::Captured);
    key(d, Key::E, false);
    assert_eq!(d.controls.game.capture(), Capture::Free);
    assert_eq!(d.controls.ui.world.ui, controls());
    let target = d.controls.game.inspection_target().unwrap();
    assert_eq!(target.id, id);
    let out = d.layout();
    assert_eq!(out.full.platform_output.num_completed_passes, 2);
    assert_eq!(out.cue, Some(Cue::Click));
    assert!(
        label(&out, "设备检查").is_some(),
        "Missing inspection panel"
    );
    assert!(
        label(&out, "沙盒使用测试动力").is_some(),
        "Missing sandbox power label"
    );
    d.finish(out);
    target
}

fn press(d: &mut Driver, name: &str) {
    let out = d.layout();
    let p = label(&out, name).expect("Missing inspection control");
    let scale = out.full.pixels_per_point;
    d.finish(out);
    point(d, p.x * scale, p.y * scale);
    d.idle();
    button(d, MouseButton::Left, ElementState::Pressed);
}

fn toggle(d: &mut Driver, enabled: bool) {
    let before = d.controls.game.inspection_target().unwrap();
    let change = Change::Pump(enabled);
    d.choose(if enabled { "启动泵" } else { "停止泵" });
    assert_eq!(
        d.controls.game.inspection().unwrap().feedback,
        &Feedback::Sent(change.clone())
    );
    let out = d.layout();
    assert!(
        out.cue.is_none() && label(&out, "等待权威回读").is_some(),
        "Unexpected cue or missing pending readback"
    );
    d.finish(out);
    wait(d, |g| g.inspection().is_some_and(|p| !p.busy()));
    let p = d.controls.game.inspection().unwrap();
    assert_eq!(p.feedback, &Feedback::Confirmed(change));
    assert_eq!((p.device.id, p.device.enabled), (before.id, enabled));
    assert!(p.device.revision > before.revision);
    eprintln!(
        "Pump #{} revision {} to {}, authoritative state {enabled}",
        before.id, before.revision, p.device.revision
    );
    let out = d.layout();
    assert!(
        label(&out, "目标字段吻合").is_some(),
        "Missing matching field confirmation"
    );
    d.finish(out);
}

fn exercise(d: &mut Driver, id: u64) {
    key(d, Key::E, false);
    key(d, Key::Escape, false);
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Free);
    let (out, close) = draft(d);
    d.controls.dispatch_world(close.unwrap(), &Forbidden);
    d.finish(out);
    assert!(d.controls.game.inspection().is_none());
    capture(d);
    let first = open(d, id);
    // Dropping Escape and Tab keeps the inspection page. The next Tab should start at Close.
    key(d, Key::Escape, false);
    let (_, leave) = draft(d);
    key(d, Key::Tab, false);
    drop(d.layout());
    key(d, Key::Tab, false);
    d.idle();
    key(d, Key::Enter, false);
    let (_, enter) = draft(d);
    assert!(matches!(enter, Some(Request::Inspection(a)) if a.next == Some(Ui::default())));
    d.idle();
    assert_eq!(d.controls.game.inspection_target(), Some(first));
    // Unpresented presses cannot pair with later releases. Never deliver a dropped complete click late.
    press(d, "启动泵");
    drop(d.layout());
    button(d, MouseButton::Left, ElementState::Released);
    d.idle();
    press(d, "启动泵");
    d.idle();
    button(d, MouseButton::Left, ElementState::Released);
    let (out, late) = draft(d);
    assert_eq!(out.cue, Some(Cue::Click));
    d.idle();
    d.controls.dispatch_world(late.unwrap(), &Forbidden);
    assert_eq!(
        d.controls.game.inspection().unwrap().feedback,
        &Feedback::Idle
    );
    toggle(d, true);
    advance(d);
    press(d, "停止泵");
    d.idle();
    d.controls.focus(false, &Forbidden);
    d.controls.focus(true, &Forbidden);
    assert!(d.controls.game.inspection().is_none());
    button(d, MouseButton::Left, ElementState::Released);
    capture(d);
    let next = open(d, id);
    assert_ne!(first.scope, next.scope);
    // Escape from the old pump page cannot close its replacement even while the new layout awaits presentation.
    let out = d.layout();
    d.controls.dispatch_world(leave.unwrap(), &Forbidden);
    assert_eq!(d.controls.game.inspection_target(), Some(next));
    d.finish(out);
    assert!(d.controls.game.inspection().unwrap().device.enabled);
    toggle(d, false);
    d.tap(Key::Tab);
    key(d, Key::Enter, true);
    d.idle();
    assert_eq!(d.controls.ui.world.ui, controls());
    d.tap(Key::Enter);
    assert_eq!(d.controls.ui.world.ui, Ui::default());
    assert!(d.controls.game.inspection().is_none());
    assert_eq!(d.controls.game.capture(), Capture::Free);
}

#[test]
#[ignore = "Requires exclusive IPv4 TLS QUIC single-player sandbox and a fresh EXA_HOST_TEST_DIR"]
fn sandbox_pump() {
    let root = PathBuf::from(std::env::var_os("EXA_HOST_TEST_DIR").unwrap());
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    assert!(root.is_absolute());
    assert!(root
        .parent()
        .unwrap()
        .canonicalize()
        .unwrap()
        .starts_with(target.canonicalize().unwrap()));
    fs::create_dir(&root).unwrap();
    eprintln!("Isolated sandbox {root:?}");
    let mut d = Driver::at(&["--singleplayer"], root);
    for _ in 0..2 {
        let out = d.layout();
        assert!(!d.controls.finish_ui(out, true, None, &Forbidden));
    }
    wait(&mut d, |g| {
        let f = g.frame();
        f.flow == Flow::World && f.connected && f.local_running && f.world.body.grounded
    });
    d.controls.ui.context.on_end_pass(
        "Inspection page relayout",
        std::sync::Arc::new(|ui| {
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx()
                    .request_discard("Check multi-pass layout commits once");
            }
        }),
    );
    capture(&mut d);
    d.tap(Key::Slash);
    assert!(d.controls.ui.editing());
    d.stroke(
        Logical::Character("industry kit".into()),
        Some("industry kit"),
        ModifiersState::empty(),
    );
    let out = d.layout();
    assert!(label(&out, "/industry kit").is_some());
    d.finish(out);
    d.tap(Key::Enter);
    wait(&mut d, |g| g.industry().is_some_and(|b| b.route.held == 16));
    d.tap(Key::Escape);
    let id = place_pump(&mut d);
    exercise(&mut d, id);
    let effects = d.controls.game.request_exit();
    d.controls.apply(effects, &Forbidden);
    wait(&mut d, |g| {
        let f = g.frame();
        f.flow == Flow::Exited && !f.local_running && !f.shutdown_pending
    });
    eprintln!("Single-player sandbox saved and stopped");
}
