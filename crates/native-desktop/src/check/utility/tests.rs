//! CPU negative cases. Stop menu clicks before Controller launch without connecting or creating a GPU.
use super::{
    authority::{Book, Ledger},
    *,
};
use crate::{check::menu, ui::Status as Ui};
use exa_desktop::Scene;
use exa_native_client::{
    input::{Capture, Panel},
    Controller,
};

use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) fn isolated() -> Result<PathBuf> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("m8i3a-menu-{}-{stamp}", std::process::id()));
    fs::create_dir(&root)?;
    Ok(root)
}

#[test]
fn digest_cannot_leak_across_presents() -> Result<()> {
    let hash = "ab".repeat(32);
    let mut row = json!({});
    bind_pixels(&mut row, false, None)?;
    ensure!(row.get("rgba_sha256").is_none());
    ensure!(bind_pixels(&mut row, false, Some(&hash)).is_err());
    ensure!(bind_pixels(&mut row, true, None).is_err());
    ensure!(bind_pixels(&mut row, true, Some(&hash.to_uppercase())).is_err());
    bind_pixels(&mut row, true, Some(&hash))?;
    ensure!(row["rgba_sha256"] == hash);
    Ok(())
}

#[test]
fn production_menu_stops_before_survival_launch() -> Result<()> {
    for dpi in [1., 1.25] {
        let dir = isolated()?;
        let start = menu::startup(&dir)?;
        ensure!(start.paths.world(true) == dir.join("world3d.bin"));
        let (mut game, file) = Controller::open(&start, Mode::Virtual)?;
        ensure!(game.set_identity_path(dir.join("client.uuid")));
        let mut ui = Ui::new(&start, file, Mode::Virtual);
        ui.install_for_layout_test();
        let mut c = Controls::new(game, Mode::Virtual, ui);
        let mut keys = Keys::default();
        let mut route = Route::default();
        let frame = Presented {
            size: [1280, 800],
            flow: Flow::Home,
            saved: false,
            solid: 0,
            scene: Scene::default(),
            landscape_seconds: None,
            rgba_sha256: None,
        };
        let mut clicks = vec![];
        let mut intercepted = false;
        for _ in 0..24 {
            let panel = c.ui.check_panel();
            let mut out = c.ui.run(&c.game.frame(), frame.size, dpi);
            out.full.textures_delta.clear();
            let layout = Layout::inspect(&out, panel, false, true);
            let action = route.action(&start, out.action.as_ref(), "None", panel)?;
            if out.action.is_some() {
                ensure!(
                    action == "StartSurvival" && clicks == ["单人游戏", "生存世界"],
                    "Survival entry click sequence mismatch"
                );
                intercepted = true;
                break;
            }
            ensure!(!c.finish_ui(out, true, None, &NoPointer));
            if let Some(batch) = route.advance(Page {
                us: 0,
                frame: &frame,
                layout: &layout,
                drawing: &Drawing::default(),
                surface_ready: false,
                after: c.ui.check_panel(),
                after_consumes: c.ui.consumes(),
                capture: c.game.capture(),
                sample: None,
                ticket: None,
                after_status: Status::default(),
            })? {
                if let Batch::Down(label, _) = batch {
                    clicks.push(label);
                }
                batch.send(&mut c, &mut keys, dpi)?;
            }
        }
        ensure!(intercepted && !c.game.frame().local_running && !c.game.frame().connected);
        ensure!(fs::read_dir(dir)?.count() == 0);
    }
    Ok(())
}

#[test]
fn every_dispatch_needs_one_matching_receipt_and_seven_ticks() -> Result<()> {
    let mut b = Book::default();
    let mut previous = Status::default();
    for n in 1..=8 {
        let tick = 10 * n as u64;
        let pending = Status { n, pending: true };
        let finished = Status { n, pending: false };
        ensure!(b.dispatch(n, previous, finished, tick).is_err());
        ensure!(b.dispatch(0, previous, pending, tick).is_err());
        b.dispatch(n, previous, pending, tick)?;
        ensure!(b.observe(previous, tick, false).is_err());
        b.observe(pending, tick, false)?;
        ensure!(b.dispatch(n, previous, pending, tick).is_err());
        b.observe(finished, tick + 1, false)?;
        b.observe(finished, tick + 2, false)?;
        ensure!(b.observe(pending, tick + 2, false).is_err());
        ensure!(b.ready_at == tick + 8 && b.receipts == n);
        ensure!(b
            .dispatch(
                n + 1,
                finished,
                Status {
                    n: n + 1,
                    pending: true
                },
                tick + 7
            )
            .is_err());
        previous = finished;
    }
    ensure!(b.observe(previous, 0, true).is_err());
    b.observe(Status::default(), 0, true)
}

#[test]
fn conserve_every_serving_and_reject_phantom_refunds() {
    let mut l = Ledger {
        coal: 1,
        generator: true,
        purifier: true,
        ..Ledger::default()
    };
    for n in 0..=6 {
        let liters = 3.25 - 0.5 * f64::from(n);
        l.reserve = n;
        l.fuel = 960_000_000 - u64::from(n) * 300_000;
        l.moles = liters / 0.01801528;
        l.energy = liters * 83600.;
        assert!(l.matches(3));
        l.fuel += 1;
        assert!(!l.matches(3));
        l.fuel -= 1;
        l.energy += 1.;
        assert!(!l.matches(3));
        l.energy -= 1.;
    }
    l.water = 3;
    assert!(!l.matches(4));
    l.reserve = 3;
    assert!(l.matches(4));
    l.purifier = false;
    assert!(l.matches(5));
    l.generator = false;
    assert!(l.matches(6));
    l.fuel = 0;
    assert!(l.matches(7) && !l.matches(8));
    l.moles = 0.;
    assert!(!l.matches(8));
    l.energy = 0.;
    assert!(l.matches(8));
    l.coal = 2;
    assert!(!l.matches(8));
}

#[test]
fn reopen_needs_new_source_and_identical_facts() -> Result<()> {
    let old = Sample {
        source: 1,
        generation: 1,
        ack: 5,
        tick: 90,
        revisions: [5, 2, 8, 10],
        ..Default::default()
    };
    let mut next = old.clone();
    next.generation += 1;
    ensure!(next.follows(&old, true).is_err());
    next.source += 1;
    next.follows(&old, true)?;
    next.revisions[3] += 1;
    ensure!(next.follows(&old, true).is_err());
    next.revisions = old.revisions;
    next.slots = json!([[0, "exa:wood", 3]]);
    ensure!(next.follows(&old, true).is_err());
    Ok(())
}

#[test]
fn reject_unarmed_readback_and_stale_activation() -> Result<()> {
    let mut route = Route::default();
    let frame = Presented {
        size: [1280, 800],
        flow: Flow::Home,
        saved: true,
        solid: 0,
        scene: Scene::default(),
        landscape_seconds: None,
        rgba_sha256: None,
    };
    let page = Page {
        us: 0,
        frame: &frame,
        layout: &Layout::default(),
        drawing: &Drawing::default(),
        surface_ready: false,
        after: Panel::Home,
        after_consumes: true,
        capture: Capture::Free,
        sample: None,
        ticket: None,
        after_status: Status::default(),
    };
    ensure!(route.advance(page).is_err());
    let start = menu::startup(&isolated()?)?;
    ensure!(route
        .action(&start, None, "Inspection", Panel::Inspection)
        .is_err());
    route.stage = Stage::Enter;
    route.click = Some(Click::Up("生存世界"));
    ensure!(route
        .action(&start, None, "None", Panel::SinglePlayer)
        .is_err());
    Ok(())
}
mod adjustment;
mod details;
mod online;
mod paging;
