//! Drive real layout with virtual input only. Avoid the desktop mouse, clipboard and graphics device.
use super::*;
use crate::ui::{
    tests::{Driver, Forbidden},
    world::tests::label,
};
use exa_native_client::input::{Capture, Edge, Event, Focus, Key};
use winit::keyboard::{Key as Logical, ModifiersState, NamedKey};

mod online;

// winit KeyEvent has private fields. Route through Input and then Controller as in the regular entry point.
fn press(d: &mut Driver, key: Key, shift: bool, synthetic: bool) {
    let logical = match key {
        Key::F6 => Logical::Named(NamedKey::F6),
        Key::Escape => Logical::Named(NamedKey::Escape),
        Key::Tab => Logical::Named(NamedKey::Tab),
        Key::Enter => Logical::Named(NamedKey::Enter),
        Key::B => Logical::Character("b".into()),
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
                modifiers: exa_native_client::input::Modifiers {
                    shift,
                    ..Default::default()
                },
            },
            consumed,
            synthetic,
            &Forbidden,
        );
    }
}

#[test]
fn unavailable_build_does_not_capture_or_steal_inventory_input() {
    let mut d = Driver::new(&["--demo"]);
    press(&mut d, Key::B, false, false);
    d.idle();
    assert_eq!(d.controls.game.capture(), Capture::Free);
    d.click();
    press(&mut d, Key::B, false, false);
    assert_eq!(d.controls.game.capture(), Capture::Captured);
    let out = d.layout();
    assert!(
        out.cue.is_none() && label(&out, "建造规格").is_none(),
        "Stale build panel or cue"
    );
    d.finish(out);
    press(&mut d, Key::Tab, false, false);
    press(&mut d, Key::B, false, false);
    d.idle();
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Inventory);
}

#[test]
fn first_leave_wins_before_layout_and_blur_discards_it() {
    for (first, second, expected) in [
        (Key::Tab, Key::Escape, Panel::Inventory),
        (Key::Escape, Key::Tab, Panel::None),
    ] {
        let mut d = Driver::new(&["--demo"]);
        // Simulate only an open UI offline. Sandbox loopback covers valid targets and actual navigation.
        let c = &mut d.controls;
        let ui = Ui {
            panel: Panel::Build,
            focus: Focus::Control,
            ..Default::default()
        };
        c.ui.world.page(ui);
        let effects = c.game.set_ui(ui);
        c.apply(effects, &Forbidden);
        let scope = c.game.frame().scope;
        press(&mut d, second, false, true);
        assert!(d.controls.ui.world.build.leaving.is_none());
        press(&mut d, first, false, false);
        press(&mut d, second, false, false);
        d.click();
        let c = &mut d.controls;
        assert_eq!(c.ui.world.build.leaving, Some((scope, expected)));
        assert_eq!(c.game.capture(), Capture::Free);
        c.focus(false, &Forbidden);
        c.focus(true, &Forbidden);
        assert!(c.ui.world.build.leaving.is_none());
        assert!(!c.ui.modal());
        d.idle();
        assert_eq!(d.controls.ui.world.ui.panel, Panel::None);
    }
}

#[test]
fn captured_demo_has_no_survival_station_readings() {
    let mut d = Driver::new(&["--demo"]);
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Captured);
    let out = d.layout();
    assert!(
        label(&out, "近区推断").is_none() && label(&out, "近区常压罐").is_none(),
        "Stale utility preview"
    );
    d.finish(out);
}
