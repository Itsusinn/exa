use super::*;
use exa_client_runtime::{
    input::{Button, Capture},
    settings::Startup,
};
use std::{
    cell::Cell,
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
struct Backend(Cell<u32>);

impl Pointer for Backend {
    fn grab(&self) -> Result<(), String> {
        self.0.set(self.0.get() + 1);
        Err("Simulated capture failure".into())
    }

    fn restore(&self) -> Result<(), String> {
        self.0.set(self.0.get() + 1);
        Ok(())
    }
}

fn controls(args: &[&str], mode: Mode) -> Controls {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("m3d1-controls-{}-{stamp}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let start = Startup::resolve(args, &root, Some(&root), |k| {
        (k == "EXA_SAVE_PATH").then(|| root.join("world.bin").into_os_string())
    })
    .unwrap();
    let (game, settings) =
        Controller::open_with_launcher(&start, mode, exa_local_server::start).unwrap();
    Controls::new(game, mode, Status::new(&start, settings, mode))
}

fn key(key: Key) -> Event<'static> {
    Event::Key {
        physical: key,
        logical: key,
        edge: Edge::Press,
        modifiers: Default::default(),
    }
}

fn click(c: &mut Controls, backend: &Backend, consumed: bool) -> bool {
    let handled = c.send(Event::Button(Button::Left, Edge::Press), consumed, backend);
    c.send(Event::Button(Button::Left, Edge::Release), true, backend);
    handled
}

#[test]
fn native_request_failure_is_reported_and_recoverable() {
    let mut c = controls(&["--demo"], Mode::Native);
    let backend = Backend::default();
    c.focus(true, &backend);
    click(&mut c, &backend, true);
    assert_eq!(backend.0.get(), 0);
    for count in [2, 4] {
        assert!(click(&mut c, &backend, false));
        assert_eq!(c.game.capture(), Capture::Free);
        assert_eq!(backend.0.get(), count);
    }
}

#[test]
fn virtual_capture_motion_blur_and_shutdown_never_touch_the_backend() {
    let mut c = controls(&["--demo", "--capture", "unused.png"], Mode::Virtual);
    let backend = Backend::default();
    c.focus(true, &backend);
    assert!(!click(&mut c, &backend, false));
    assert_eq!(c.game.capture(), Capture::Captured);
    c.send(Event::Motion { dx: 40., dy: 0. }, false, &backend);
    assert!((c.game.camera().unwrap().view.yaw - 0.1).abs() < 1e-6);
    c.send(key(Key::W), false, &backend);
    let effect = c.game.tick(0.08);
    c.apply(effect, &backend);
    let at = c.game.frame().world.body.position;
    c.focus(false, &backend);
    c.focus(true, &backend);
    assert_eq!(c.game.capture(), Capture::Free);
    assert!(!click(&mut c, &backend, false));
    let effect = c.game.tick(0.08);
    c.apply(effect, &backend);
    assert_eq!(c.game.frame().world.body.position, at);
    let effect = c.game.request_exit();
    c.apply(effect, &backend);
    c.restore(&backend);
    assert_eq!(c.game.frame().flow, Flow::Exited);
    assert_eq!(backend.0.get(), 0);
}

#[test]
fn escape_cancels_before_second_present_and_never_starts_a_session() {
    let mut c = controls(&["--singleplayer"], Mode::Virtual);
    let backend = Backend::default();
    c.focus(true, &backend);
    let effect = c.game.menu_presented();
    c.apply(effect, &backend);
    assert_eq!(c.game.frame().flow, Flow::Entering);
    assert!(c.send(key(Key::Escape), false, &backend));
    let effect = c.game.menu_presented();
    c.apply(effect, &backend);
    let frame = c.game.frame();
    assert_eq!(frame.flow, Flow::Home);
    assert!(!frame.local_running && !frame.connected && !frame.shutdown_pending);
}
