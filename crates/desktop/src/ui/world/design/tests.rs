//! Use the real controller and desktop routing. Test rejection and invalidation offline.
use super::*;
use crate::ui::{
    tests::{Driver, Forbidden, KeyFlags},
    world::tests::label,
};
use exa_client_runtime::input::{Capture, Key};

fn key(d: &mut Driver, key: Key, shift: bool, synthetic: bool) {
    d.controls.panel_key(
        key,
        KeyFlags {
            shift,
            ui_shift: shift,
            synthetic,
        },
    );
}

fn relayout(d: &Driver) {
    d.controls.ui.context.on_end_pass(
        "Design page relayout",
        std::sync::Arc::new(|ui| {
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx()
                    .request_discard("Check multi-pass layout commits once");
            }
        }),
    );
}

fn draft(d: &mut Driver) -> (Output, Option<Request>) {
    let (out, request) = d.layout_with_request();
    assert_eq!(out.full.platform_output.num_completed_passes, 2);
    (out, request)
}

#[test]
fn demo_rejects_design_and_inventory_owns_the_batch() {
    let mut d = Driver::new(&["--demo"]);
    relayout(&d);
    d.click();
    key(&mut d, Key::J, false, false);
    assert_eq!(d.controls.game.capture(), Capture::Captured);
    key(&mut d, Key::Tab, false, false);
    key(&mut d, Key::J, false, false);
    d.idle();
    let (out, request) = draft(&mut d);
    assert!(
        request.is_none() && label(&out, "二元蒸馏设计器").is_none(),
        "Stale designer or request"
    );
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Inventory);
    assert!(d.controls.game.design().is_none());
    assert_eq!(
        d.controls.ui.design_shutdown(Shutdown::Exit),
        Some(Shutdown::Exit)
    );
    d.finish(out);
}

#[test]
fn absent_design_rejects_late_layout_and_releases_the_modal() {
    let mut d = Driver::new(&["--demo"]);
    relayout(&d);
    // Keep only the stale desktop panel. With no offline design the UI must request closure.
    d.controls.ui.world.page(Ui {
        panel: Panel::Design,
        focus: Focus::Control,
        ..Ui::default()
    });
    let (first, old) = draft(&mut d);
    assert!(first.consumed && first.cue.is_none());
    let (second, next) = draft(&mut d);
    let Some(Request::Design(old)) = old else {
        panic!("Unavailable design should request page close")
    };
    // Test stale dispatch before sync_panel closes the missing design normally.
    let c = &mut d.controls;
    assert_eq!(c.ui.dispatch_design(&mut c.game, *old), Effects::default());
    assert_eq!(c.ui.world.ui.panel, Panel::Design);
    d.controls.dispatch_world(next.unwrap(), &Forbidden);
    assert_eq!(d.controls.ui.world.ui, Ui::default());
    d.finish(second);
    d.assert_delayed_capture();
}
