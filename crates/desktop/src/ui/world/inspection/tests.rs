//! Check input ownership, stale pages and layout offline. Loopback provides devices and readings.
use super::*;
use crate::ui::{
    tests::{Driver, Forbidden},
    world::tests::label,
};
use exa_client_runtime::input::{Capture, Key};
use winit::event::{Ime, WindowEvent};

mod utility;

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
    d.controls.panel_key(Key::Tab, Default::default());
    d.controls.panel_key(Key::E, Default::default());
    d.idle();
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Inventory);
    assert!(d.controls.game.inspection_target().is_none());
}

#[test]
fn missing_target_closes_once_and_dropped_close_cannot_commit() {
    let mut d = Driver::new(&["--demo"]);
    // Keep a stale desktop target after Controller loses the inspection page. Create no devices or buttons.
    d.controls.ui.world.page(controls());
    let (first, old) = d.layout_with_request();
    assert!(first.consumed && first.cue.is_none() && first.ui.is_none());
    let (out, current) = d.layout_with_request();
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
    d.assert_delayed_capture();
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
