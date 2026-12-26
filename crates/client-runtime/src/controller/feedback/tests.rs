use super::*;
use exa_client_session::session::Session;
use exa_protocol::{GroundItem3d, InventoryEntry, LogEntry, STONE};
use exa_simulation::grid::Grid;

const CELL: Cell = [-3, 8, 6];
const NEXT: Cell = [-3, 9, 6];
const MINE: Intent = Intent::Edit {
    target: CELL,
    face: [0, 1, 0],
    yaw: 0.,
    place: false,
};
const PLACE: Intent = Intent::Edit {
    target: CELL,
    face: [0, 1, 0],
    yaw: 0.,
    place: true,
};

fn sample() -> Model {
    let mut session = Session::default();
    session.load_demo();
    let m = &mut session.model;
    m.items.clear();
    m.inventory = Default::default();
    m.body.position = [0.; 3];
    m.player_id = 7;
    m.terrain = Grid::unknown();
    assert!(m.terrain.apply_chunk([-16, 0, 0], &[AIR; 4096]));
    m.terrain.set(CELL, STONE);
    std::mem::take(m)
}

fn frame(m: &Model) -> Frame<'_> {
    Frame {
        world: m,
        flow: Flow::World,
        scope: Scope::default(),
        generation: 2,
        render_position: [0.; 3],
        rotation: [0.; 2],
        seat_pending: false,
        frontier_source: Some(1),
        status: "connected",
        connected: true,
        demo: false,
        local_running: true,
        shutdown_pending: false,
        local_error: false,
    }
}

fn stock(m: &mut Model, qty: u32) {
    m.inventory.revision += 1;
    m.inventory.slots[0] = (qty > 0).then(|| InventoryEntry {
        item_id: "exa:stone".into(),
        quantity: qty,
        instance: None,
    });
}

fn observe(m: &Model, now: Instant, intent: Intent) -> (Observer, Scope) {
    let f = frame(m);
    let mut o = Observer::default();
    o.observe(&f, intent, now);
    assert!(o.window.is_some());
    (o, f.scope)
}

#[test]
fn block_and_inventory_can_arrive_in_either_order_only_once() {
    let mut m = sample();
    let now = Instant::now();
    let (mut o, scope) = observe(&m, now, MINE);
    let update = |o: &mut Observer, m: &Model| {
        o.advance(
            &Frame { scope, ..frame(m) },
            now + Duration::from_millis(849),
        )
    };
    update(&mut o, &m);
    assert_eq!(o.output, Feedback::default());
    stock(&mut m, 1);
    update(&mut o, &m);
    assert_eq!(o.output, Feedback::default());
    m.terrain.set(CELL, AIR);
    update(&mut o, &m);
    assert_eq!(
        o.output.contact,
        Some(Contact::Mine {
            cell: CELL,
            item: "exa:stone".into()
        })
    );
    update(&mut o, &m);
    assert!(o.output.contact.is_none());
    m.terrain.set(CELL, STONE);
    let (mut o, scope) = observe(&m, now, PLACE);
    m.terrain.set(NEXT, STONE);
    o.advance(&Frame { scope, ..frame(&m) }, now);
    assert!(o.output.contact.is_none());
    stock(&mut m, 0);
    o.advance(&Frame { scope, ..frame(&m) }, now);
    assert_eq!(
        o.output.contact,
        Some(Contact::Place {
            cell: NEXT,
            item: "exa:stone".into()
        })
    );
}

#[test]
fn lost_coverage_rejection_changed_owner_and_expiry_are_terminal() {
    let now = Instant::now();
    for case in [
        "error",
        "life",
        "unknown",
        "late",
        "revision",
        "gain",
        "source",
        "generation",
        "player",
        "status",
        "scope",
        "offline",
        "teleport",
        "dead",
        "ambiguous",
    ] {
        let mut m = sample();
        let (mut o, scope) = observe(&m, now, MINE);
        if case == "unknown" {
            let terrain = std::mem::replace(&mut m.terrain, Grid::unknown());
            o.advance(&Frame { scope, ..frame(&m) }, now);
            m.terrain = terrain;
        }
        if case == "ambiguous" {
            o.observe(&Frame { scope, ..frame(&m) }, MINE, now);
        }
        stock(&mut m, if case == "gain" { 2 } else { 1 });
        m.terrain.set(CELL, AIR);
        match case {
            "revision" => m.inventory.revision += 1,
            "error" => m.container_error = "rejected".into(),
            "player" => m.player_id += 1,
            "teleport" => m.body.position[0] = 2.1,
            "dead" => m.hp = 0,
            "life" => o.previous.as_mut().unwrap().0.life = Some(CharacterLife::default()),
            _ => (),
        }
        let mut f = Frame { scope, ..frame(&m) };
        match case {
            "offline" => f.connected = false,
            "source" => f.frontier_source = Some(2),
            "generation" => f.generation += 1,
            "status" => f.status = "queue full",
            "scope" => f.scope = Scope::default(),
            _ => (),
        }
        o.advance(&f, if case == "late" { now + TIMEOUT } else { now });
        assert!(o.output.contact.is_none(), "{case}");
        assert!(
            o.window
                .is_none_or(|w| matches!(w.evidence, Evidence::Ambiguous)),
            "{case}"
        );
    }
}

#[test]
fn rapid_commands_extend_the_deadline_and_ambiguous_neighbors_never_emit() {
    let now = Instant::now();
    let mut m = sample();
    stock(&mut m, 1);
    let (mut o, scope) = observe(&m, now, PLACE);
    let f = Frame { scope, ..frame(&m) };
    for dt in [800, 1600] {
        o.observe(&f, MINE, now + Duration::from_millis(dt));
        assert!(matches!(
            o.window.as_ref().unwrap().evidence,
            Evidence::Ambiguous
        ));
    }
    let t = now + Duration::from_millis(2450);
    o.observe(&f, PLACE, t);
    assert!(matches!(
        o.window.as_ref().unwrap().evidence,
        Evidence::Tracking(_)
    ));
    m.terrain.set(NEXT, STONE);
    m.terrain.set([-3, 7, 6], STONE);
    stock(&mut m, 0);
    o.advance(&Frame { scope, ..frame(&m) }, t);
    assert!(o.output.contact.is_none() && o.window.is_none());
}

#[test]
fn pickup_requires_one_removed_id_local_log_and_balance() {
    let now = Instant::now();
    for case in [
        "ok",
        "supplies",
        "translated",
        "other",
        "duplicate",
        "retained",
        "gain",
        "ambiguous",
        "limit",
        "many",
        "outside",
    ] {
        let mut m = sample();
        let id = if matches!(case, "supplies" | "translated") {
            exa_protocol::FIELD_SUPPLIES
        } else {
            "exa:stone"
        };
        let n = match case {
            "limit" => 16,
            "many" => 17,
            "ambiguous" => 2,
            _ => 1,
        };
        let position = [if case == "outside" { 2. } else { 1. }, 0., 0.];
        for i in 0..n {
            m.items.push(GroundItem3d {
                id: u32::MAX - i,
                position,
                item_id: id.into(),
                instance: None,
            });
        }
        let entry = LogEntry {
            text: format!(
                "Player {} picked up {}.",
                if case == "other" { 8 } else { 7 },
                if case == "translated" {
                    crate::item_name(&m, id)
                } else {
                    m.item_label(id)
                }
            ),
            turn: 0,
            color: 0,
        };
        if case == "duplicate" {
            m.log.push(entry.clone());
        }
        let f = frame(&m);
        let scope = f.scope;
        let mut o = Observer::default();
        o.observe(&f, Intent::Pickup, now);
        assert_eq!(
            matches!(o.window.as_ref().unwrap().evidence, Evidence::Ambiguous),
            matches!(case, "many" | "outside")
        );
        if case != "duplicate" {
            m.log.push(entry);
        }
        if case == "ambiguous" {
            m.items.clear();
        } else if case != "retained" {
            m.items.remove(0);
        }
        stock(&mut m, if case == "gain" { 2 } else { 1 });
        m.inventory.slots[0].as_mut().unwrap().item_id = id.into();
        o.advance(&Frame { scope, ..frame(&m) }, now);
        assert_eq!(
            o.output.contact,
            matches!(case, "ok" | "supplies" | "limit").then_some(Contact::Pickup { position }),
            "{case}"
        );
    }
}

#[test]
fn superseded_feedback_never_replaces_the_new_notice_with_a_late_hit_or_timeout() {
    let now = Instant::now();
    let mut m = sample();
    let (mut observer, scope) = observe(&m, now, MINE);
    let reason = ActionNotice::Problem("未发送 · 目标或物品已变化，请重选");
    observer.report(reason.clone(), now);
    stock(&mut m, 1);
    m.terrain.set(CELL, AIR);
    for at in [now, now + TIMEOUT] {
        observer.advance(&Frame { scope, ..frame(&m) }, at);
        assert!(observer.output.contact.is_none());
        assert_eq!(observer.notice, Some((now, reason.clone())));
    }
    assert!(observer.window.is_none());
}

#[test]
fn hurt_requires_a_continuous_living_character() {
    let now = Instant::now();
    let mut m = sample();
    let scope = Scope::default();
    let mut o = Observer::default();
    for (hp, x, hurt) in [
        (100, 0., false),
        (90, 0., true),
        (90, 1., false),
        (80, 4., false),
        (0, 4., false),
        (70, 4., false),
    ] {
        m.hp = hp;
        m.body.position[0] = x;
        o.advance(&Frame { scope, ..frame(&m) }, now);
        assert_eq!(o.output.hurt, hurt);
    }
}

#[test]
fn exact_face_and_single_inventory_change_are_required_for_a_notice() {
    let now = Instant::now();
    for case in [
        "other face",
        "other slot",
        "extra item",
        "terrain only",
        "bag only",
    ] {
        let mut m = sample();
        stock(&mut m, 1);
        m.inventory.slots[1] = m.inventory.slots[0].clone();
        let (mut o, scope) = observe(&m, now, PLACE);
        if case != "bag only" {
            m.terrain.set(
                if case == "other face" {
                    [-3, 7, 6]
                } else {
                    NEXT
                },
                STONE,
            );
        }
        if case != "terrain only" {
            m.inventory.revision += 1;
            m.inventory.slots[usize::from(case == "other slot")] = None;
        }
        if case == "extra item" {
            m.inventory.slots[2] = Some(InventoryEntry {
                item_id: "exa:wood".into(),
                quantity: 1,
                instance: None,
            });
        }
        let f = Frame { scope, ..frame(&m) };
        o.advance(&f, now);
        assert!(o.output.contact.is_none(), "{case}");
        o.advance(&f, now + TIMEOUT);
        assert!(
            matches!(o.notice, Some((_, ActionNotice::Problem(_)))),
            "{case}"
        );
    }
}

#[test]
fn old_errors_do_not_block_a_retry_or_confirm_repeated_requests() {
    let now = Instant::now();
    let mut m = sample();
    m.container_error = "old warning".into();
    let (mut o, scope) = observe(&m, now, MINE);
    o.advance(&Frame { scope, ..frame(&m) }, now);
    assert!(matches!(o.notice, Some((_, ActionNotice::Waiting(_)))));
    m.container_error.clear();
    stock(&mut m, 1);
    m.terrain.set(CELL, AIR);
    let f = Frame { scope, ..frame(&m) };
    o.advance(&f, now);
    assert!(matches!(o.notice, Some((_, ActionNotice::Inventory(_)))));
    let notice = o.notice.clone();
    o.advance(&f, now + TIMEOUT);
    assert_eq!(o.notice, notice);
    o.observe(&f, PLACE, now + TIMEOUT);
    o.observe(&f, PLACE, now + TIMEOUT);
    let f = Frame { scope, ..frame(&m) };
    o.advance(&f, now + TIMEOUT * 2);
    assert!(matches!(o.notice, Some((_, ActionNotice::Problem(_)))));
}
