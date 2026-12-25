//! Run in isolation. Start IPv4 loopback through the regular single-player entry with certificate verification.
use super::*;
use exa_native_client::{frontier::Status, Flow};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, MouseScrollDelta, TouchPhase, WindowEvent},
};

fn wait(d: &mut Driver, ready: impl Fn(&Frame<'_>) -> bool) {
    let until = Instant::now() + Duration::from_secs(45);
    loop {
        let c = &mut d.controls;
        // Skip layout. Receive and release receipts promptly even without rendering.
        c.tick_world(0., &Forbidden);
        let f = c.game.frame();
        assert!(!f.local_error, "Session check failed: {:?}", f);
        if ready(&f) {
            return;
        }
        assert!(
            Instant::now() < until && !matches!(f.flow, Flow::Home | Flow::Exited),
            "Session wait failed: {f:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn capture(d: &mut Driver) {
    d.idle();
    d.window(WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(510., 320.),
    });
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Captured);
}

fn open(d: &mut Driver, previous: Option<u64>) {
    capture(d);
    v(d);
    assert_eq!(d.controls.game.capture(), Capture::Free);
    assert_eq!(d.controls.ui.world.ui, Frontier::ui());
    assert!(!d.controls.ui.editing());
    let out = d.layout();
    assert_eq!(out.full.platform_output.num_completed_passes, 2);
    assert_eq!(out.cue, Some(Cue::Click));
    assert!(label(&out, "车辆与居民").is_some(), "Missing vehicle panel");
    assert!(label(&out, "刷新首页").is_some(), "Missing refresh control");
    if let Some(id) = previous {
        assert!(
            label(&out, &format!("追踪 #{id}")).is_some(),
            "Missing tracking action for target {id}"
        );
    }
    d.finish(out);
    let out = d.layout();
    assert_eq!(out.cue, None);
    d.finish(out);
}

fn refresh(d: &mut Driver, id: u64) {
    d.window(WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::LineDelta(0., -1.),
        phase: TouchPhase::Moved,
    });
    d.tap(Key::Digit(9));
    d.choose("刷新首页");
    let c = &d.controls;
    let f = c.game.frame();
    let online = f.world.online().unwrap();
    assert_eq!(online.private().unwrap().tracking.request_id, id - 1);
    let pending = online.dialogue().unwrap().pending_page().unwrap();
    assert_eq!(pending.request_id, id);
    assert_eq!(c.ui.world.frontier.ui.feedback().page, Status::Waiting(id));
    assert_eq!(c.game.capture(), Capture::Free);
    assert_eq!(c.ui.world.ui.panel, Panel::Frontier);
}

fn receipt(d: &mut Driver, id: u64) {
    wait(d, |f| {
        f.world
            .online()
            .and_then(|o| o.private())
            .is_some_and(|v| v.tracking.request_id == id)
    });
    let c = &d.controls;
    let f = c.game.frame();
    let online = f.world.online().unwrap();
    let view = online.private().unwrap();
    assert_eq!(view.player_id, f.world.player_id);
    assert_eq!(
        view.generation,
        f.world.survival.as_ref().unwrap().life.generation
    );
    assert_eq!(view.tracking.after, None);
    assert!(online.dialogue().unwrap().pending_page().is_none());
    let feedback = c.ui.world.frontier.ui.feedback();
    assert!(matches!(feedback.page, Status::Completed(n, _) if n == id));
    assert_eq!(feedback.vehicle, Status::Idle);
    assert_eq!(feedback.resident, Status::Idle);
    eprintln!(
        "Tracking #{id} receipt, player {}, generation {}, tick {:?}, paused {}",
        view.player_id,
        view.generation,
        online.tick(),
        c.ui.menu.visible()
    );
}

#[test]
#[ignore = "Requires exclusive IPv4 TLS QUIC loopback and a fresh EXA_HOST_TEST_DIR"]
fn survival_tracking_twice() {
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
    eprintln!("Isolated single-player world {root:?}");
    let mut d = Driver::at(&["--singleplayer", "--survival"], root.clone());
    for _ in 0..2 {
        let out = d.layout();
        assert!(!d.controls.finish_ui(out, true, None, &Forbidden));
    }
    wait(&mut d, |f| {
        f.flow == Flow::World
            && f.connected
            && f.local_running
            && f.world.online().and_then(|o| o.private()).is_some()
    });
    d.controls.ui.context.on_end_pass(
        "Frontier page relayout",
        std::sync::Arc::new(|ui| {
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx()
                    .request_discard("Check no duplicate submission within a frame");
            }
        }),
    );
    d.idle();
    let inventory = |d: &Driver| {
        let i = &d.controls.game.frame().world.inventory;
        (i.revision, i.selected)
    };
    let initial = inventory(&d);
    v(&mut d);
    assert!(!d.controls.ui.modal());

    // Collapse before the first layout. Neither the world nor inventory should receive later left clicks or Tab.
    capture(&mut d);
    v(&mut d);
    v(&mut d);
    d.click();
    d.tap(Key::Tab);
    assert_eq!(d.controls.ui.world.ui.panel, Panel::None);
    assert_eq!(d.controls.game.capture(), Capture::Free);

    open(&mut d, None);
    d.tap(Key::Tab);
    d.tap(Key::Arrow(Direction::Right));
    d.tap(Key::Arrow(Direction::Left));
    d.tap(Key::Enter);
    assert_eq!(d.controls.ui.world.ui.panel, Panel::None);
    open(&mut d, None);
    refresh(&mut d, 1);
    d.tap(Key::Escape);
    assert!(!d.controls.ui.menu.visible());
    assert_eq!(d.controls.ui.world.ui.panel, Panel::None);
    receipt(&mut d, 1);

    open(&mut d, Some(1));
    d.controls.focus(false, &Forbidden);
    d.controls.focus(true, &Forbidden);
    assert_eq!(d.controls.ui.world.ui.panel, Panel::None);
    assert_eq!(d.controls.game.capture(), Capture::Free);
    open(&mut d, Some(1));
    refresh(&mut d, 2);
    v(&mut d);
    d.idle();
    assert_eq!(d.controls.ui.world.ui.panel, Panel::None);
    d.idle();
    d.tap(Key::Escape);
    assert!(d.controls.ui.menu.visible());
    receipt(&mut d, 2);
    assert_eq!(inventory(&d), initial);
    assert_eq!(d.controls.game.capture(), Capture::Free);

    let effects = d.controls.game.request_exit();
    d.controls.apply(effects, &Forbidden);
    wait(&mut d, |f| {
        f.flow == Flow::Exited && !f.local_running && !f.shutdown_pending
    });
    assert_eq!(
        d.controls.ui.world.frontier.ui.feedback().page,
        Status::Idle
    );
    assert!(root.join("isolated.bin").is_file());
    eprintln!("Controller exited, local server saved and stopped, tracking released");
}
