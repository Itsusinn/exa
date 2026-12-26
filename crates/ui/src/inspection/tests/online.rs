//! Run separately with a live TLS Controller and only virtual keys, camera motion and egui pointer events.
use super::*;
use exa_client_runtime::{input::Capture, inventory::Shortcut, Command, Flow};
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
#[cfg(feature = "gpu")]
mod target;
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
