//! Check input ownership, stale pages and layout offline. Loopback provides devices and readings.
use super::*;
use crate::ui::{
    tests::{Driver, Forbidden},
    world::tests::label,
};
use exa_native_client::input::{Capture, Edge, Event, Key};
use winit::{
    event::{Ime, WindowEvent},
    keyboard::{Key as Logical, NamedKey},
};

mod online;
mod utility;

// winit KeyEvent has private fields. Collect UI events before routing physical keys as in normal operation.
fn key(d: &mut Driver, key: Key, synthetic: bool) {
    let logical = match key {
        Key::E => Logical::Character("e".into()),
        Key::Escape => Logical::Named(NamedKey::Escape),
        Key::Enter => Logical::Named(NamedKey::Enter),
        Key::Tab => Logical::Named(NamedKey::Tab),
        _ => unreachable!(),
    };
    let c = &mut d.controls;
    for edge in [Edge::Press, Edge::Release] {
        c.sync_ui(&Forbidden);
        let ui = &mut c.ui;
        let consumed = ui.consumes();
        if consumed && !synthetic && ui.focused && !ui.blocked {
            ui.input.key(
                &logical,
                logical.to_text(),
                edge == Edge::Press,
                false,
                ui.editing(),
                &ui.platform,
            );
        }
        c.translated(
            Event::Key {
                physical: key,
                logical: key,
                edge,
                modifiers: Default::default(),
            },
            consumed,
            synthetic,
            &Forbidden,
        );
    }
}

fn draft(d: &mut Driver) -> (Output, Option<Request>) {
    let c = &mut d.controls;
    let (mut out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
    out.full.textures_delta.clear();
    (out, request)
}

#[test]
fn demo_and_queued_bag_do_not_open_inspection() {
    let mut d = Driver::new(&["--demo"]);
    d.tap(Key::E);
    assert_eq!(d.controls.game.capture(), Capture::Free);
    d.click();
    d.tap(Key::E);
    let out = d.layout();
    assert!(
        label(&out, "E 查看设备").is_none(),
        "Unexpected inspection hint"
    );
    assert!(
        label(&out, "设备检查").is_none(),
        "Unexpected inspection panel"
    );
    assert!(out.cue.is_none());
    d.finish(out);
    assert_eq!(d.controls.game.capture(), Capture::Captured);
    key(&mut d, Key::Tab, false);
    key(&mut d, Key::E, false);
    d.idle();
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Inventory);
    assert!(d.controls.game.inspection_target().is_none());
}

#[test]
fn missing_target_closes_once_and_dropped_close_cannot_commit() {
    let mut d = Driver::new(&["--demo"]);
    // Keep a stale desktop target after Controller loses the inspection page. Create no devices or buttons.
    d.controls.ui.world.page(controls());
    let (first, old) = draft(&mut d);
    assert!(first.consumed && first.cue.is_none() && first.ui.is_none());
    let (out, current) = draft(&mut d);
    let c = &mut d.controls;
    let Some(Request::Inspection(old)) = old else {
        panic!("Missing target should request page close")
    };
    let effects = c.ui.dispatch_inspection(&mut c.game, *old);
    assert_eq!(effects, Effects::default());
    assert_eq!(c.ui.world.ui.panel, Panel::Inspection);
    c.dispatch_world(current.unwrap(), &Forbidden);
    assert_eq!(c.ui.world.ui, Ui::default());
    assert!(c.ui.consumes());
    d.finish(out);
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Free);
    d.idle();
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Captured);
}

#[test]
fn editing_blur_seat_and_owner_change_forget_local_input() {
    let mut d = Driver::new(&["--demo"]);
    let c = &mut d.controls;
    for boundary in 0..3 {
        c.ui.world.page(Ui {
            focus: Focus::Text,
            ..controls()
        });
        let mut frame = c.game.frame();
        assert_eq!(c.ui.sync_world(&frame), None);
        assert!(c.ui.editing());
        let preedit = WindowEvent::Ime(Ime::Preedit("九".into(), None));
        assert!(c.ui.event(&preedit, Capture::Free));
        assert!(c.ui.input.composition.active);
        c.ui.world.inspection.opening = true;
        match boundary {
            0 => frame.seat_pending = true,
            1 => frame.generation += 1,
            _ => c.ui.focus(false),
        }
        assert_eq!(c.ui.sync_world(&frame), Some(Ui::default()));
        assert!(!c.ui.input.composition.active && !c.ui.editing());
        assert!(!c.ui.world.inspection.opening);
        c.ui.focus(true);
        assert_eq!(c.ui.sync_world(&c.game.frame()), None);
    }
}
