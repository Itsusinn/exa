//! Live single-player sandbox. Session allocates loopback ports and verifies certificates. Virtual input only.
use super::{directory, ColumnDesign, Phase};
use crate::{
    controller::Ui,
    host::sandbox::{advance, click, exit, key_event, start, wait},
    input::{Button, Capture, Edge, Key},
    Command, CommandError, Controller,
};
use std::{thread, time::Duration};

const TIMEOUT: Duration = Duration::from_secs(60);

fn open(g: &mut Controller) {
    let _ = click(g, Button::Left);
    assert_eq!(g.capture(), Capture::Captured);
    let intent = g
        .event(key_event(Key::J, Edge::Press), false)
        .intent
        .unwrap();
    let _ = g.event(key_event(Key::J, Edge::Release), false);
    let _ = g.open_design(&intent).unwrap();
    assert_eq!(g.capture(), Capture::Free);
    assert!(g.open_design(&intent).is_err());
    assert_eq!(g.design().unwrap().report.phase, Phase::Ready);
}

fn edit(g: &mut Controller, draft: ColumnDesign) {
    let action = g.design().unwrap().edit(draft).unwrap();
    g.apply_design(action).unwrap();
}

fn submit(g: &mut Controller) {
    let revision = g.design().unwrap().revision();
    let action = g.design().unwrap().calculate().unwrap();
    g.apply_design(action).unwrap();
    let page = g.design().unwrap();
    assert_ne!(page.revision(), revision);
    assert_eq!(page.report.phase, Phase::Queued);
    assert!(page.report.result.is_none());
    assert!(page.calculate().is_none());
    assert_eq!(page.submitted, Some(&page.draft().spec));
}

#[test]
#[ignore = "requires exclusive local TLS QUIC and a fresh EXA_HOST_TEST_DIR"]
fn sandbox_design_cancel_recalculate_and_build() {
    assert!(std::env::var_os("EXA_HOST_TEST_DIR").is_some());
    let dir = directory();
    eprintln!("design sandbox directory {dir:?}");
    let (mut g, paths) = start(&dir, TIMEOUT);
    eprintln!(
        "entered single-player sandbox {:?}",
        g.frame().world.body.position
    );
    let _ = g.dispatch(g.frame().scope, Command::Chat("/fly".into()));
    wait(&mut g, TIMEOUT, |g| g.frame().world.flying);
    // Sandbox commands have a cooldown of 15 authoritative steps.
    advance(&mut g, TIMEOUT, 16);
    let y = g.frame().world.body.position[1];
    let _ = g.dispatch(g.frame().scope, Command::Chat("/tp ~ ~36 ~".into()));
    wait(&mut g, TIMEOUT, |g| {
        g.frame().world.body.position[1] > y + 34.
    });
    eprintln!("left ground {:?}", g.frame().world.body.position);
    let bag = g.frame().world.inventory.slots.clone();
    let equipment = g.frame().world.equipment_revision;
    open(&mut g);
    let mut draft = ColumnDesign::default();
    draft.spec.trays = 12;
    edit(&mut g, draft);
    submit(&mut g);
    let running = g.design().unwrap().revision();
    let cancel = g.design().unwrap().cancel().unwrap();
    g.apply_design(cancel.clone()).unwrap();
    assert_ne!(g.design().unwrap().revision(), running);
    assert_eq!(g.design().unwrap().report.phase, Phase::Cancelled);
    assert!(g.column_temperatures().is_none());
    edit(&mut g, ColumnDesign::default());
    let mut changed = ColumnDesign::default();
    changed.spec.reflux_ratio = 3.;
    for attempt in 0..20 {
        submit(&mut g);
        assert_eq!(g.apply_design(cancel.clone()), Err(CommandError::Stale));
        edit(&mut g, changed.clone());
        wait(&mut g, TIMEOUT, |g| !g.design().unwrap().report.pending());
        let page = g.design().unwrap();
        if page.report.phase != Phase::Rejected {
            break;
        }
        // Previous work may still be cancelling on the server. Retry only explicit busy responses.
        assert!(
            page.report.message.contains("忙") && attempt < 19,
            "Missing busy notice or too many retries"
        );
        thread::sleep(Duration::from_millis(50));
        edit(&mut g, ColumnDesign::default());
    }
    let page = g.design().unwrap();
    eprintln!(
        "recalculation request {:?}, phase {:?}",
        page.report.request_id, page.report.phase
    );
    assert_eq!(page.report.phase, Phase::Completed);
    assert!(page.report.request_id.unwrap() > 1 && page.report.outdated);
    let result = page.report.result.unwrap();
    assert_eq!(result.spec, ColumnDesign::default().spec);
    assert_eq!(result.stages.len(), 7);
    assert!(result.distillate_butane_fraction > 0.5 && result.bottoms_butane_fraction < 0.5);
    assert!(result.max_component_residual_mol_s < 1e-6 && result.max_energy_residual_w < 0.1);
    assert!(result.condenser_duty_w > 0. && result.reboiler_duty_w > 0.);
    let mut tower = ColumnDesign {
        diameter: 4,
        ..Default::default()
    };
    edit(&mut g, tower.clone());
    assert!(!g.design().unwrap().report.outdated);
    let _ = g.set_ui(Ui::default());
    assert!(g.column_temperatures().is_none());
    open(&mut g);
    let stale = g
        .design()
        .unwrap()
        .use_column(&g.industry().unwrap())
        .unwrap();
    let unbound = g.industry().unwrap().use_column(tower.clone()).unwrap();
    tower.spec.pressure_pa = 100_000.;
    tower.spec.butane_fraction = 0.99;
    edit(&mut g, tower.clone());
    assert_eq!(g.apply_design(stale), Err(CommandError::Stale));
    assert_eq!(g.apply_build(unbound), Err(CommandError::Unavailable));
    submit(&mut g);
    wait(&mut g, TIMEOUT, |g| !g.design().unwrap().report.pending());
    let page = g.design().unwrap();
    eprintln!(
        "out-of-range request {:?}, phase {:?}",
        page.report.request_id, page.report.phase
    );
    assert_eq!(page.report.phase, Phase::Failed);
    assert!(page.report.result.is_none() && page.report.explanation().is_some());
    page.file(&paths).save().unwrap();
    let revision = page.revision();
    let apply = page.use_column(&g.industry().unwrap()).unwrap();
    g.apply_design(apply).unwrap();
    assert_ne!(g.design().unwrap().revision(), revision);
    edit(&mut g, ColumnDesign::default());
    assert_eq!(g.industry().unwrap().column, Some(&tower));
    assert_eq!(tower.size(), [4, 8, 4]);
    let import = g.design().unwrap().file(&paths).import().unwrap();
    g.apply_design(import).unwrap();
    submit(&mut g);
    let old = g.design().unwrap().cancel().unwrap();
    let _ = g.set_ui(Ui::default());
    assert!(g.design().is_none());
    assert!(g.column_temperatures().is_none());
    open(&mut g);
    assert_eq!(g.design().unwrap().draft(), &tower);
    assert!(g.apply_design(old).is_err());
    advance(&mut g, TIMEOUT, 24);
    assert_eq!(g.design().unwrap().report.phase, Phase::Ready);
    assert_eq!(g.frame().world.inventory.slots, bag);
    assert_eq!(g.frame().world.equipment_revision, equipment);
    submit(&mut g);
    let _ = g.focus(false);
    assert!(g.design().is_none());
    exit(&mut g, TIMEOUT);
    assert!(!g.frame().local_error && g.industry().is_none());
    assert!(dir.join("world.bin").is_file());
}
