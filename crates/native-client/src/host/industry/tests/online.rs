//! Live local server on 127.0.0.1:0 with session certificate. Use only virtual keys and relative motion.
use super::{Kind, PipeAnchor};
use crate::{
    controller::{Effects, Ui},
    host::sandbox::{advance, aim, capture, chat, click, exit, item_slot, key, start, wait},
    industry::Operation,
    input::{Button, Event, Key, Panel},
    Command, CommandError, Controller,
};
use exa_protocol::{TankSize, AIR, PIPE_ITEM};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(45);

type Cell = [i32; 3];

fn center([x, y, z]: Cell, height: f32) -> [f32; 3] {
    [x as f32 + 0.5, y as f32 + height, z as f32 + 0.5]
}

// Connect two vertical pipes above the same side to keep the player off the route.
fn pair(g: &mut Controller) -> [Cell; 2] {
    let [x, y, z] = g.frame().world.body.position.map(|v| v.floor() as i32);
    for d in [2, -2, 3, -3] {
        for t in [-1, 0, 1, -2] {
            for cells in [
                [[x + t, y, z + d], [x + t + 1, y, z + d]],
                [[x + d, y, z + t], [x + d, y, z + t + 1]],
            ] {
                if cells.iter().all(|&p| {
                    aim(g, center(p, 0.));
                    g.industry().unwrap().preview.is_some_and(|v| {
                        v.blocked.is_none() && v.device.origin == p && v.device.axis == 1
                    }) && g.frame().world.terrain.get([p[0], y + 1, p[2]]) == AIR
                }) {
                    return cells;
                }
            }
        }
    }
    panic!("no adjacent visible buildable pipe locations with headroom near spawn");
}

fn pipes(g: &Controller) -> u32 {
    g.industry().unwrap().route.held
}

fn place(g: &mut Controller, p: Cell) -> PipeAnchor {
    advance(g, TIMEOUT, 7);
    aim(g, center(p, 0.));
    let before = pipes(g);
    let preview = g.industry().unwrap().preview.unwrap();
    assert!(
        g.block_hint().is_none(),
        "block guide overlapped a device preview"
    );
    assert_eq!((preview.device.origin, preview.blocked), (p, None));
    assert_eq!(click(g, Button::Right).dispatch, Some(Ok(())));
    wait(g, TIMEOUT, |g| {
        let m = g.frame().world;
        pipes(g) + 1 == before && m.terrain.equipment.values().any(|d| d.origin == p)
    });
    aim(g, center(p, 1.));
    let d = g.industry().unwrap().target.unwrap();
    assert_eq!((d.kind, d.origin, d.axis), (Kind::Pipe, p, 1));
    eprintln!("placed riser {} {:?}, remaining {}", d.id, p, pipes(g));
    PipeAnchor {
        id: d.id,
        revision: d.revision,
        port: 1,
    }
}

fn begin(g: &mut Controller, p: Cell, expected: PipeAnchor) {
    aim(g, center(p, 1.));
    assert_eq!(key(g, Key::P).dispatch, Some(Ok(())));
    let _ = g.set_ui(Ui::default());
    assert_eq!(click(g, Button::Left), Effects::default());
    let route = g.industry().unwrap().route;
    assert_eq!(route.target.unwrap().key, expected);
    assert_eq!(click(g, Button::Right).dispatch, Some(Ok(())));
    let pending = g.industry().unwrap().route.pending.unwrap();
    assert!(g.block_hint().is_none());
    assert_eq!(pending.operation, Operation::Begin);
    assert_eq!(
        click(g, Button::Right).dispatch,
        Some(Err(CommandError::Unavailable))
    );
    wait(g, TIMEOUT, |g| {
        g.industry().unwrap().route.pending.is_none()
    });
    let route = g.industry().unwrap().route;
    let receipt = route.receipt.unwrap();
    assert_eq!(receipt.request, pending);
    assert_eq!(receipt.retained, Some(expected));
    assert_eq!(route.start.unwrap().key, expected);
    eprintln!(
        "start request {:?}, active {}",
        receipt.request, receipt.active
    );
}

#[test]
#[ignore = "isolated temporary directory, IPv4 loopback and live single-player sandbox"]
fn sandbox_build_remove_and_pipe_route() {
    let dir = crate::host_dir::create("industry", true);
    let (mut g, _) = start(&dir, TIMEOUT);
    chat(&mut g, "/industry kit");
    wait(&mut g, TIMEOUT, |g| pipes(g) == 16);
    capture(&mut g);
    let slot = item_slot(&g, PIPE_ITEM);
    assert_eq!(g.industry().unwrap().selected, Some(Kind::Tank));
    let _ = g.set_ui(Ui {
        panel: Panel::Build,
        ..Default::default()
    });
    let size = TankSize {
        diameter: 3,
        height: 4,
    };
    let ticket = g.industry().unwrap().set_tank(size).unwrap();
    assert_eq!(g.apply_build(ticket.clone()), Ok(()));
    assert_eq!(g.industry().unwrap().tank, Some(size));
    let _ = g.set_ui(Ui::default());
    assert!(g.apply_build(ticket).is_err());
    assert_eq!(key(&mut g, Key::R), Effects::default());
    let edit = Command::EditBlock {
        yaw: 0.,
        pitch: -0.4,
        place: true,
    };
    assert_eq!(
        g.dispatch(g.frame().scope, edit).dispatch,
        Some(Err(CommandError::Unavailable))
    );
    capture(&mut g);
    // Select the next slot and wheel back to the pipe in one batch without an intervening snapshot.
    assert_eq!(key(&mut g, Key::Digit(slot + 2)).dispatch, Some(Ok(())));
    assert_eq!(g.event(Event::Wheel(1.), false).dispatch, Some(Ok(())));
    assert!(g.industry().is_none());
    assert_eq!(
        click(&mut g, Button::Right).dispatch,
        Some(Err(CommandError::Unavailable))
    );
    wait(&mut g, TIMEOUT, |g| {
        g.frame().world.inventory.selected == slot
    });
    assert_eq!(key(&mut g, Key::R).dispatch, Some(Ok(())));
    let [a, b] = pair(&mut g);
    let old = place(&mut g, a);
    advance(&mut g, TIMEOUT, 7);
    assert_eq!(click(&mut g, Button::Left).dispatch, Some(Ok(())));
    wait(&mut g, TIMEOUT, |g| {
        !g.frame().world.terrain.equipment.contains_key(&old.id) && pipes(g) == 16
    });
    eprintln!("removed {} and recovered one pipe", old.id);
    let first = place(&mut g, a);
    let second = place(&mut g, b);
    advance(&mut g, TIMEOUT, 7);

    // Cancel queued Begin before advancing. A late reply must not revive the start after reopening the tool.
    aim(&mut g, center(a, 1.));
    let _ = key(&mut g, Key::P);
    assert_eq!(click(&mut g, Button::Right).dispatch, Some(Ok(())));
    assert!(key(&mut g, Key::Escape).cancel_route);
    let cancel = g.industry().unwrap().route.pending.unwrap();
    assert_eq!(cancel.operation, Operation::Cancel);
    let _ = key(&mut g, Key::P);
    advance(&mut g, TIMEOUT, 7);
    let route = g.industry().unwrap().route;
    assert!(route.active && route.start.is_none() && route.receipt.is_none());
    let _ = g.focus(false);
    assert!(!g.industry().unwrap().route.active);
    assert_eq!(key(&mut g, Key::R), Effects::default());
    let _ = g.focus(true);
    capture(&mut g);
    begin(&mut g, a, first);
    assert!(key(&mut g, Key::Escape).cancel_route);
    wait(&mut g, TIMEOUT, |g| {
        g.industry().unwrap().route.pending.is_none()
    });
    let route = g.industry().unwrap().route;
    assert!(!route.active && route.start.is_none() && route.cells.is_empty());
    assert_eq!(route.receipt.unwrap().request.operation, Operation::Cancel);
    eprintln!("cancel request {:?}", route.receipt.unwrap().request);

    begin(&mut g, a, first);
    let y = g.frame().world.body.position[1];
    chat(&mut g, "/fly");
    wait(&mut g, TIMEOUT, |g| g.frame().world.flying);
    // Separate sandbox commands by 15 authoritative steps and device edits by six.
    advance(&mut g, TIMEOUT, 16);
    chat(&mut g, "/tp ~ ~36 ~");
    wait(&mut g, TIMEOUT, |g| {
        g.frame().world.body.position[1] > y + 34. && !g.industry().unwrap().route.active
    });
    assert!(g.industry().unwrap().route.start.is_none());
    eprintln!("route expired 36 metres from start");
    advance(&mut g, TIMEOUT, 16);
    chat(&mut g, "/tp ~ ~-36 ~");
    wait(&mut g, TIMEOUT, |g| {
        (g.frame().world.body.position[1] - y).abs() < 0.1
    });
    begin(&mut g, a, first);
    aim(&mut g, center(b, 1.));
    let route = g.industry().unwrap().route;
    assert_eq!(route.target.unwrap().key, second);
    assert!(route.can_submit() && route.elbows >= 2, "{route:?}");
    let plan = route.cells.to_vec();
    let left = pipes(&g) - plan.len() as u32;
    assert_eq!(click(&mut g, Button::Right).dispatch, Some(Ok(())));
    let pending = g.industry().unwrap().route.pending.unwrap();
    assert_eq!(pending.operation, Operation::Lay);
    wait(&mut g, TIMEOUT, |g| {
        let route = g.industry().unwrap().route;
        route.pending.is_none()
            && route.held == left
            && plan.iter().all(|&(p, ends)| {
                g.frame()
                    .world
                    .terrain
                    .equipment
                    .values()
                    .any(|d| d.kind == Kind::Pipe && d.origin == p && d.pipe_ends == Some(ends))
            })
    });
    let route = g.industry().unwrap().route;
    assert_eq!(route.receipt.unwrap().request, pending);
    assert!(route.start.is_none() && route.cells.is_empty());
    eprintln!(
        "authoritative route {plan:?}, remaining {left}, receipt {:?}",
        route.receipt.unwrap().request
    );
    assert!(key(&mut g, Key::Digit(1)).cancel_route);
    wait(&mut g, TIMEOUT, |g| g.frame().world.inventory.selected == 0);
    assert!(!g.industry().unwrap().route.active);
    let _ = key(&mut g, Key::Digit(slot + 1));
    wait(&mut g, TIMEOUT, |g| {
        g.frame().world.inventory.selected == slot
    });
    let _ = key(&mut g, Key::P);
    assert!(g.industry().unwrap().route.active);
    let _ = g.set_ui(Ui {
        panel: Panel::Inventory,
        ..Default::default()
    });
    assert!(!g.industry().unwrap().route.active);
    assert_eq!(click(&mut g, Button::Right), Effects::default());
    exit(&mut g, TIMEOUT);
    assert!(!g.frame().local_error && g.industry().is_none());
}
