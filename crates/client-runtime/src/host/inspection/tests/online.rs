//! Virtual input and a live local server. Create saves and identities only in the explicit isolated directory.
use super::{Assembly, AssemblyStatus, Change, Feedback, Kind, Shortcut};
use crate::{
    controller::{Effects, Ui},
    host::sandbox::{advance, aim, capture, chat, click, exit, item_slot, key, start, wait},
    input::{Button, Capture, Key},
    Controller,
};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(45);

fn inspect(g: &mut Controller, id: u64) {
    let e = key(g, Key::E).intent.unwrap();
    let Some(Shortcut::Inspect { id: hit, revision }) = e.inventory else {
        panic!("E missed equipment");
    };
    assert_eq!(hit, id);
    let _ = g.open_inspection(&e).unwrap();
    let t = g.inspection_target().unwrap();
    assert_eq!((t.id, t.revision), (id, revision));
    assert_eq!(g.capture(), Capture::Free);
    assert!(g.open_inspection(&e).is_err());
    assert_eq!(click(g, Button::Right), Effects::default());
    assert_eq!(key(g, Key::R), Effects::default());
}

// Select a valid shared preview without altering the world, player or ray.
fn place(g: &mut Controller, kind: Kind) -> u64 {
    let slot = item_slot(g, kind.item_id());
    capture(g);
    assert_eq!(key(g, Key::Digit(slot + 1)).dispatch, Some(Ok(())));
    wait(g, TIMEOUT, |g| g.frame().world.inventory.selected == slot);
    let [x, y, z] = g.frame().world.body.position.map(f32::floor);
    for r in [2., -2., 3., -3.] {
        for t in [-1., 0., 1., -2.] {
            for [a, b] in [[r, t], [t, r]] {
                aim(g, [x + a + 0.5, y, z + b + 0.5]);
                let Some(preview) = g.industry().unwrap().preview else {
                    continue;
                };
                if preview.blocked.is_some() || preview.device.origin[1] != y as i32 {
                    continue;
                }
                assert_eq!(preview.device.kind, kind);
                let origin = preview.device.origin;
                assert_eq!(click(g, Button::Right).dispatch, Some(Ok(())));
                wait(g, TIMEOUT, |g| {
                    g.frame()
                        .world
                        .terrain
                        .equipment
                        .values()
                        .any(|d| d.kind == kind && d.origin == origin)
                });
                advance(g, TIMEOUT, 7);
                aim(g, origin.map(|v| v as f32 + 0.5));
                let d = g.industry().unwrap().target.unwrap();
                assert_eq!((d.kind, d.origin), (kind, origin));
                let id = d.id;
                inspect(g, id);
                eprintln!("E inspection {kind:?} #{id} {origin:?}");
                return id;
            }
        }
    }
    panic!("no suitable {kind:?} placement near spawn");
}

#[test]
#[ignore = "isolated sandbox over IPv4 loopback with session certificate"]
fn sandbox_inspect_pump_and_check_assembly() {
    let dir = crate::host_dir::create("inspection", true);
    let (mut g, _) = start(&dir, TIMEOUT);
    chat(&mut g, "/industry kit");
    wait(&mut g, TIMEOUT, |g| {
        g.industry().unwrap().selected == Some(Kind::Tank)
    });

    let id = place(&mut g, Kind::Pump);
    let p = g.inspection().unwrap();
    let revision = p.device.revision;
    assert!(!p.device.enabled);
    let action = p.toggle_pump().unwrap();
    g.apply_inspection(action.clone()).unwrap();
    assert_eq!(
        g.inspection().unwrap().feedback,
        &Feedback::Sent(Change::Pump(true))
    );
    assert!(g.apply_inspection(action.clone()).is_err());
    wait(&mut g, TIMEOUT, |g| !g.inspection().unwrap().busy());
    let p = g.inspection().unwrap();
    assert_eq!(p.feedback, &Feedback::Confirmed(Change::Pump(true)));
    assert!(p.device.enabled && p.device.id == id && p.device.revision > revision);
    assert_eq!(p.device, &g.frame().world.terrain.equipment[&id]);
    eprintln!(
        "pump #{id} enabled, revision {revision} to {}",
        p.device.revision
    );
    let old = p.reverse_pump().unwrap();
    let scope = p.target().scope;
    let _ = g.focus(false);
    assert!(g.inspection().is_none());
    let _ = g.focus(true);
    assert_eq!(click(&mut g, Button::Left), Effects::default());
    inspect(&mut g, id);
    assert_ne!(g.inspection_target().unwrap().scope, scope);
    assert!(g.apply_inspection(old).is_err());
    assert!(!g.inspection().unwrap().device.pump_reversed);
    eprintln!("pump #{id} reopened after focus loss, old reversal ticket invalid");
    let _ = g.set_ui(Ui::default());
    advance(&mut g, TIMEOUT, 7);

    let master = place(&mut g, Kind::HeatExchanger);
    let check = g.inspection().unwrap().check_assembly().unwrap();
    g.apply_inspection(check.clone()).unwrap();
    assert_eq!(g.inspection().unwrap().assembly, Assembly::Waiting);
    // Reopen without advancing the session. The new page must reject the original report.
    let _ = g.set_ui(Ui::default());
    assert_eq!(click(&mut g, Button::Left), Effects::default());
    inspect(&mut g, master);
    advance(&mut g, TIMEOUT, 18);
    assert_eq!(g.inspection().unwrap().assembly, Assembly::Idle);
    assert!(g.apply_inspection(check).is_err());
    eprintln!("exchanger #{master} idle on reopen, old inspection ticket invalid");
    let next = g.inspection().unwrap().check_assembly().unwrap();
    g.apply_inspection(next).unwrap();
    wait(&mut g, TIMEOUT, |g| {
        matches!(g.inspection().unwrap().assembly, Assembly::Report(_))
    });
    let Assembly::Report(report) = g.inspection().unwrap().assembly else {
        unreachable!()
    };
    assert_eq!((report.request_id, report.master_id), (2, master));
    assert_eq!(report.status, AssemblyStatus::Incomplete);
    assert_eq!(report.lines.len(), 4);
    eprintln!(
        "exchanger connections request {}, master {}, lines {}",
        report.request_id,
        report.master_id,
        report.lines.len()
    );
    exit(&mut g, TIMEOUT);
    assert!(!g.frame().local_error && g.inspection().is_none());
}
