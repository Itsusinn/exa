//! Create no window or device. Exercise private pages and requests separately on loopback.
use super::*;
use crate::ui::{
    tests::{Driver, Forbidden},
    world::tests::label,
};
use exa_native_client::{
    controller::Ui,
    input::{Direction, Edge, Event, Key},
};
use winit::keyboard::Key as Logical;

mod online;

// winit KeyEvent has private fields. Route through Input and then Controller as on desktop.
fn v(d: &mut Driver) {
    let c = &mut d.controls;
    for edge in [Edge::Press, Edge::Release] {
        c.sync_ui(&Forbidden);
        let ui = &mut c.ui;
        let consumed = ui.consumes();
        if consumed && ui.focused && !ui.blocked {
            ui.input.key(
                &Logical::Character("v".into()),
                Some("v"),
                edge == Edge::Press,
                false,
                ui.editing(),
                &ui.platform,
            );
        }
        c.translated(
            Event::Key {
                physical: Key::V,
                logical: Key::V,
                edge,
                modifiers: Default::default(),
            },
            consumed,
            false,
            &Forbidden,
        );
    }
}

#[test]
fn demo_does_not_offer_or_open_a_private_page() {
    let mut d = Driver::new(&["--demo"]);
    v(&mut d);
    d.click();
    v(&mut d);
    d.controls.tick_world(0., &Forbidden);
    let out = d.layout();
    assert!(
        label(&out, "车辆与居民").is_none(),
        "Unexpected vehicle panel"
    );
    assert!(out.cue.is_none());
    d.finish(out);
    assert_eq!(d.controls.game.capture(), Capture::Captured);
    d.tap(Key::Tab);
    v(&mut d);
    d.idle();
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Inventory);
}

#[test]
fn waiting_and_ack_keep_the_page_but_another_scope_closes_it() {
    let mut d = Driver::new(&["--demo"]);
    let c = &mut d.controls;
    // Test only the desktop lifecycle. Both waiting and receipt occur between draws.
    let mut frame = c.game.frame();
    c.ui.world.page(Frontier::ui());
    assert_eq!(c.ui.sync_world(&frame), None);
    for pending in [true, false] {
        frame.seat_pending = pending;
        frame.scope = Scope::default();
        assert_eq!(c.ui.sync_world(&frame), None);
        assert!(c.ui.consumes());
        assert_eq!(c.ui.world.ui, Frontier::ui());
    }
    frame.scope = Scope::default();
    assert_eq!(c.ui.sync_world(&frame), Some(Ui::default()));
    c.ui.world.page(Frontier::ui());
    frame.seat_pending = true;
    frame.generation += 1;
    assert_eq!(c.ui.sync_world(&frame), Some(Ui::default()));
}

#[test]
fn lost_private_page_cannot_route_tab_or_click_into_play() {
    let mut d = Driver::new(&["--demo"]);
    let c = &mut d.controls;
    // Keep the stale UI with no online model available for the next layout.
    c.ui.world.page(Frontier::ui());
    let effects = c.game.set_ui(Frontier::ui());
    c.apply(effects, &Forbidden);
    v(&mut d);
    d.click();
    d.tap(Key::Tab);
    assert_eq!(d.controls.ui.world.ui.panel, Panel::None);
    assert!(d.controls.ui.consumes());
    assert_eq!(d.controls.game.capture(), Capture::Free);
    d.idle();
    assert!(!d.controls.ui.consumes());
}

#[test]
fn resident_and_container_keep_distinct_controls() {
    let hint = target_hint(
        Target::Resident(7),
        Some(inventory::Target::Container([4, 2, 1])),
    );
    assert!(
        hint.text.contains("V 与居民交谈") && hint.text.contains("E 打开容器"),
        "Missing conversation or container shortcut"
    );
    assert!(!hint.invalid);
}

#[test]
fn shared_sight_keeps_both_shortcuts() {
    use exa_native_client::{frontier, inventory};

    let hint = target_hint(
        frontier::Target::Resident(7),
        Some(inventory::Target::Equipment { id: 2, revision: 3 }),
    );
    assert!(!hint.invalid);
    assert!(
        hint.text.contains("V 与居民交谈") && hint.text.contains("E 查看设备"),
        "Missing conversation or inspection shortcut"
    );
}
