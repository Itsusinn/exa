//! Virtual input and a live local server. Create saves and identities only in the explicit isolated directory.
use super::{Assembly, AssemblyStatus, Change, Feedback, Kind, Shortcut};
use crate::{
    controller::{Effects, Ui},
    input::{Button, Capture, Edge, Event, Key, Mode},
    settings::Startup,
    Command, Controller, Flow,
};
use exa_protocol::GameMode;
use exa_simulation::EYE_HEIGHT;
use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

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
            "{:?} {} {:?} {} {:?}",
            f.flow,
            f.status,
            f.world.body.position,
            f.world.container_error,
            g.inspection().map(|p| (p.device, p.feedback, p.assembly))
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn advance(g: &mut Controller, ticks: u64) {
    let tick = |g: &Controller| g.frame().world.online().unwrap().tick().unwrap();
    let end = tick(g) + ticks;
    wait(g, |g| tick(g) >= end);
}

fn key(g: &mut Controller, k: Key) -> Effects<'static> {
    let event = |edge| Event::Key {
        physical: k,
        logical: k,
        edge,
        modifiers: Default::default(),
    };
    let out = g.event(event(Edge::Press), false);
    let _ = g.event(event(Edge::Release), false);
    out
}

fn click(g: &mut Controller, b: Button) -> Effects<'static> {
    let out = g.event(Event::Button(b, Edge::Press), false);
    let _ = g.event(Event::Button(b, Edge::Release), false);
    out
}

fn aim(g: &mut Controller, pos: [f32; 3]) {
    let mut eye = g.frame().world.body.position;
    eye[1] += EYE_HEIGHT;
    let [x, y, z]: [f32; 3] = std::array::from_fn(|i| pos[i] - eye[i]);
    let view = g.camera().unwrap().view;
    let dx = f64::from(x.atan2(-z) - view.yaw) / 0.0025;
    let dy = f64::from(view.pitch - y.atan2(x.hypot(z))) / 0.0025;
    let _ = g.event(Event::Motion { dx, dy }, false);
}

fn inspect(g: &mut Controller, id: u64) {
    let e = key(g, Key::E).intent.unwrap();
    let Some(Shortcut::Inspect { id: hit, revision }) = e.inventory else {
        panic!("E missed equipment");
    };
    assert_eq!(hit, id);
    let _ = g.open_inspection(&e).unwrap();
    let t = g.inspection_target().unwrap();
    assert_eq!((t.id, t.revision), (id, revision));
    assert_eq!(g.capture(), Capture::Free);
    assert!(g.open_inspection(&e).is_err());
    assert_eq!(click(g, Button::Right), Effects::default());
    assert_eq!(key(g, Key::R), Effects::default());
}

// Select a valid shared preview without altering the world, player or ray.
fn place(g: &mut Controller, kind: Kind) -> u64 {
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
    assert_eq!(click(g, Button::Left), Effects::default());
    assert_eq!(g.capture(), Capture::Captured);
    assert_eq!(key(g, Key::Digit(slot + 1)).dispatch, Some(Ok(())));
    wait(g, |g| g.frame().world.inventory.selected == slot);
    let [x, y, z] = g.frame().world.body.position.map(f32::floor);
    for r in [2., -2., 3., -3.] {
        for t in [-1., 0., 1., -2.] {
            for [a, b] in [[r, t], [t, r]] {
                aim(g, [x + a + 0.5, y, z + b + 0.5]);
                let Some(preview) = g.industry().unwrap().preview else {
                    continue;
                };
                if preview.blocked.is_some() || preview.device.origin[1] != y as i32 {
                    continue;
                }
                assert_eq!(preview.device.kind, kind);
                let origin = preview.device.origin;
                assert_eq!(click(g, Button::Right).dispatch, Some(Ok(())));
                wait(g, |g| {
                    g.frame()
                        .world
                        .terrain
                        .equipment
                        .values()
                        .any(|d| d.kind == kind && d.origin == origin)
                });
                advance(g, 7);
                aim(g, origin.map(|v| v as f32 + 0.5));
                let d = g.industry().unwrap().target.unwrap();
                assert_eq!((d.kind, d.origin), (kind, origin));
                let id = d.id;
                inspect(g, id);
                eprintln!("E inspection {kind:?} #{id} {origin:?}");
                return id;
            }
        }
    }
    panic!("no suitable {kind:?} placement near spawn");
}

#[test]
#[ignore = "isolated sandbox over IPv4 loopback with session certificate"]
fn sandbox_inspect_pump_and_check_assembly() {
    let root = PathBuf::from(std::env::var_os("EXA_HOST_TEST_DIR").unwrap());
    let dir = root.join(format!("inspection-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    eprintln!("inspection sandbox directory {dir:?}");
    let start = Startup::resolve(["--singleplayer"], &dir, Some(&dir), |key| {
        (key == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
    })
    .unwrap();
    let (mut g, _) = Controller::open(&start, Mode::Virtual).unwrap();
    assert!(g.set_identity_path(dir.join("id")));
    let _ = g.focus(true);
    let _ = g.menu_presented();
    let _ = g.menu_presented();
    wait(&mut g, |g| {
        let f = g.frame();
        f.flow == Flow::World && f.local_running && f.connected && f.world.body.grounded
    });
    assert_eq!(g.frame().world.calendar.unwrap().0, GameMode::Sandbox);
    let kit = Command::Chat("/industry kit".into());
    assert_eq!(g.dispatch(g.frame().scope, kit).dispatch, Some(Ok(())));
    wait(&mut g, |g| {
        g.industry().unwrap().selected == Some(Kind::Tank)
    });

    let id = place(&mut g, Kind::Pump);
    let p = g.inspection().unwrap();
    let revision = p.device.revision;
    assert!(!p.device.enabled);
    let action = p.toggle_pump().unwrap();
    g.apply_inspection(action.clone()).unwrap();
    assert_eq!(
        g.inspection().unwrap().feedback,
        &Feedback::Sent(Change::Pump(true))
    );
    assert!(g.apply_inspection(action.clone()).is_err());
    wait(&mut g, |g| !g.inspection().unwrap().busy());
    let p = g.inspection().unwrap();
    assert_eq!(p.feedback, &Feedback::Confirmed(Change::Pump(true)));
    assert!(p.device.enabled && p.device.id == id && p.device.revision > revision);
    assert_eq!(p.device, &g.frame().world.terrain.equipment[&id]);
    eprintln!(
        "pump #{id} enabled, revision {revision} to {}",
        p.device.revision
    );
    let old = p.reverse_pump().unwrap();
    let scope = p.target().scope;
    let _ = g.focus(false);
    assert!(g.inspection().is_none());
    let _ = g.focus(true);
    assert_eq!(click(&mut g, Button::Left), Effects::default());
    inspect(&mut g, id);
    assert_ne!(g.inspection_target().unwrap().scope, scope);
    assert!(g.apply_inspection(old).is_err());
    assert!(!g.inspection().unwrap().device.pump_reversed);
    eprintln!("pump #{id} reopened after focus loss, old reversal ticket invalid");
    let _ = g.set_ui(Ui::default());
    advance(&mut g, 7);

    let master = place(&mut g, Kind::HeatExchanger);
    let check = g.inspection().unwrap().check_assembly().unwrap();
    g.apply_inspection(check.clone()).unwrap();
    assert_eq!(g.inspection().unwrap().assembly, Assembly::Waiting);
    // Reopen without advancing the session. The new page must reject the original report.
    let _ = g.set_ui(Ui::default());
    assert_eq!(click(&mut g, Button::Left), Effects::default());
    inspect(&mut g, master);
    advance(&mut g, 18);
    assert_eq!(g.inspection().unwrap().assembly, Assembly::Idle);
    assert!(g.apply_inspection(check).is_err());
    eprintln!("exchanger #{master} idle on reopen, old inspection ticket invalid");
    let next = g.inspection().unwrap().check_assembly().unwrap();
    g.apply_inspection(next).unwrap();
    wait(&mut g, |g| {
        matches!(g.inspection().unwrap().assembly, Assembly::Report(_))
    });
    let Assembly::Report(report) = g.inspection().unwrap().assembly else {
        unreachable!()
    };
    assert_eq!((report.request_id, report.master_id), (2, master));
    assert_eq!(report.status, AssemblyStatus::Incomplete);
    assert_eq!(report.lines.len(), 4);
    eprintln!("exchanger connections {report:?}");
    let _ = g.request_exit();
    wait(&mut g, |g| {
        g.frame().flow == Flow::Exited && !g.frame().shutdown_pending
    });
    assert!(!g.frame().local_error && g.inspection().is_none());
}
