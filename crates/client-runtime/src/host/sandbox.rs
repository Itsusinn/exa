//! Live single-player sandbox with virtual input and a session certificate.
use crate::{
    controller::Effects,
    input::{Button, Capture, Edge, Event, Key, Mode},
    settings::{Paths, Startup},
    Command, Controller, Flow, GameMode,
};
use exa_simulation::EYE_HEIGHT;
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

#[track_caller]
pub(super) fn wait(g: &mut Controller, timeout: Duration, ready: impl Fn(&Controller) -> bool) {
    let until = Instant::now() + timeout;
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

pub(super) fn start(dir: &Path, timeout: Duration) -> (Controller, Paths) {
    let start = Startup::resolve(["--singleplayer"], dir, Some(dir), |key| {
        (key == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
    })
    .unwrap();
    let (mut g, _) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
    assert!(g.set_identity_path(dir.join("id")));
    let _ = g.focus(true);
    let _ = g.menu_presented();
    let _ = g.menu_presented();
    wait(&mut g, timeout, |g| {
        let f = g.frame();
        f.flow == Flow::World && f.local_running && f.connected && f.world.body.grounded
    });
    assert_eq!(g.frame().world.calendar.unwrap().0, GameMode::Sandbox);
    (g, start.paths)
}

pub(super) fn exit(g: &mut Controller, timeout: Duration) {
    let _ = g.request_exit();
    wait(g, timeout, |g| {
        g.frame().flow == Flow::Exited && !g.frame().shutdown_pending
    });
}

pub(super) fn advance(g: &mut Controller, timeout: Duration, steps: u64) {
    let tick = |g: &Controller| g.frame().world.online().unwrap().tick().unwrap();
    let next = tick(g) + steps;
    wait(g, timeout, |g| tick(g) >= next);
}

pub(super) fn chat(g: &mut Controller, text: &str) {
    assert_eq!(
        g.dispatch(g.frame().scope, Command::Chat(text.into()))
            .dispatch,
        Some(Ok(()))
    );
}

pub(super) fn key_event(k: Key, edge: Edge) -> Event<'static> {
    Event::Key {
        physical: k,
        logical: k,
        edge,
        modifiers: Default::default(),
    }
}

pub(super) fn key(g: &mut Controller, k: Key) -> Effects<'static> {
    let out = g.event(key_event(k, Edge::Press), false);
    let _ = g.event(key_event(k, Edge::Release), false);
    out
}

pub(super) fn click(g: &mut Controller, b: Button) -> Effects<'static> {
    let out = g.event(Event::Button(b, Edge::Press), false);
    let _ = g.event(Event::Button(b, Edge::Release), false);
    out
}

pub(super) fn capture(g: &mut Controller) {
    assert_eq!(click(g, Button::Left), Effects::default());
    assert_eq!(g.capture(), Capture::Captured);
}

pub(super) fn aim(g: &mut Controller, position: [f32; 3]) {
    let mut eye = g.frame().world.body.position;
    eye[1] += EYE_HEIGHT;
    let [x, y, z]: [f32; 3] = std::array::from_fn(|i| position[i] - eye[i]);
    let view = g.camera().unwrap().view;
    let dx = f64::from(x.atan2(-z) - view.yaw) / 0.0025;
    let dy = f64::from(view.pitch - y.atan2(x.hypot(z))) / 0.0025;
    let _ = g.event(Event::Motion { dx, dy }, false);
}

pub(super) fn item_slot(g: &Controller, id: &str) -> u8 {
    g.frame()
        .world
        .inventory
        .slots
        .iter()
        .position(|v| v.as_ref().is_some_and(|item| item.item_id == id))
        .unwrap() as u8
}
