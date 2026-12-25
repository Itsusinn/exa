use super::*;
use exa_model::relief::DELIVERY_TICKS;

fn ids(frame: &PrivateSnapshot) -> Vec<u32> {
    frame.tracking.rows.iter().map(|r| r.id).collect()
}

#[test]
fn live_exclusive_pages_survive_earlier_insertion_and_delivery_at_the_cursor() {
    let (mut w, _peer) = room(37);
    let _other = login(&mut w, 2);
    supply(&mut w);
    for i in (1..19).rev() {
        accept(&mut w, 1, resident(i));
        accept(&mut w, 2, resident(i + 18));
    }
    let first = read(&mut w, 1);
    assert_eq!(first.tracking.request_id, 0);
    assert_eq!(first.tracking.after, None);
    assert!(!first.echoes(&page(1, 0, None)));
    assert_eq!(first.tracking.total, 18);
    assert_eq!(ids(&first), (1..=16).map(resident).collect::<Vec<_>>());
    assert_eq!(first.tracking.next_after, Some(resident(16)));
    assert!(scene(&w, 1).resident(resident(16)).is_none());
    let second = read(&mut w, 2);
    assert_eq!(second.tracking.total, 18);
    assert_eq!(ids(&second), (19..=34).map(resident).collect::<Vec<_>>());
    assert_eq!(second.tracking.next_after, Some(resident(34)));
    let other_tail = seek(&mut w, page(2, 1, second.tracking.next_after));
    assert_eq!(ids(&other_tail), [resident(35), resident(36)]);
    assert_eq!(other_tail.tracking.next_after, None);
    assert_eq!(other_tail.scores.valley_aid, 0);
    assert_eq!(read(&mut w, 1), first);

    let next = page(1, 1, first.tracking.next_after);
    let tail = seek(&mut w, next);
    assert_eq!(ids(&tail), [resident(17), resident(18)]);
    assert_eq!(tail.tracking.next_after, None);
    accept(&mut w, 1, resident(0));
    let inserted = read(&mut w, 1);
    assert_eq!(inserted.tracking.total, 19);
    assert_eq!(ids(&inserted), ids(&tail));
    deliver(&mut w, resident(16));
    let paid = read(&mut w, 1);
    assert!(paid.echoes(&next));
    assert_eq!(paid.scores.valley_aid, 1);
    assert_eq!(paid.tracking.total, 18);
    assert_eq!(ids(&paid), ids(&tail));

    let empty = seek(&mut w, page(1, 2, Some(u32::MAX)));
    assert_eq!(empty.tracking.total, 18);
    assert!(empty.tracking.rows.is_empty() && empty.tracking.next_after.is_none());
    let lower = seek(&mut w, page(1, 3, Some(0)));
    let reset = seek(&mut w, page(1, 4, None));
    assert_eq!(ids(&reset), (0..16).map(resident).collect::<Vec<_>>());
    assert_eq!(lower.tracking.rows, reset.tracking.rows);
    assert_eq!(reset.tracking.next_after, Some(resident(15)));
    assert!(!reset.echoes(&next));
    assert_eq!(read(&mut w, 2), other_tail);
    assert_eq!(
        seek(&mut w, page(2, 4, None)).tracking.rows,
        second.tracking.rows
    );
    assert_eq!(read(&mut w, 1), reset);
}

#[test]
fn wrong_calendar_cannot_settle_a_default_during_refresh_and_expiry_is_once() {
    let (mut w, _peer) = room(2);
    accept(&mut w, 1, resident(0));
    w.advance_calendar().unwrap();
    accept(&mut w, 1, resident(1));
    let request = page(1, 9, Some(resident(0)));
    let before = seek(&mut w, request);
    assert_eq!(before.tracking.total, 2);
    assert_eq!(before.scores.valley_aid, 0);
    while w.clock.elapsed_ticks() < DELIVERY_TICKS - 1 {
        w.advance_calendar().unwrap();
    }
    let frame = read(&mut w, 1);
    assert_eq!(frame.elapsed_ticks, DELIVERY_TICKS - 1);
    let public = scene(&w, 1);
    let facts = w.frontier_snapshot().unwrap();
    let clock = w.clock;
    w.clock.advance_tick(); // Deliberately skip the roster step while a panel is open.
    assert!(w
        .private_snapshot(1, &public)
        .unwrap_err()
        .to_string()
        .contains("InvalidClock"));
    w.clock = clock;
    assert_eq!(w.frontier_snapshot().unwrap(), facts);
    assert_eq!(read(&mut w, 1), frame);
    w.advance_calendar().unwrap();
    let settled = read(&mut w, 1);
    assert!(settled.echoes(&request));
    assert_eq!(settled.tracking.total, 1);
    assert_eq!(ids(&settled), [resident(1)]);
    assert_eq!(settled.tracking.rows[0].tick, DELIVERY_TICKS);
    assert_eq!(settled.scores.valley_aid, -1);
    assert_eq!(read(&mut w, 1), settled);
    let all = seek(&mut w, page(1, 10, None));
    assert_eq!(all.scores, settled.scores);
    assert_eq!(ids(&all), ids(&settled));
}

#[test]
fn latest_patrol_is_required_on_screen_and_wire_errors_cannot_publish_partial_pages() {
    let (mut w, _peer) = room(1);
    accept(&mut w, 1, resident(0));
    w.players.get_mut(&1).unwrap().character.body.position = [20., 7., 8.5];
    let stale = scene(&w, 1);
    let first = read(&mut w, 1);
    assert!(first.selection.is_none());
    for _ in 0..12 {
        w.advance_calendar().unwrap();
        w.step_residents();
    }
    let public = scene(&w, 1);
    let fresh = read(&mut w, 1);
    let row = &fresh.tracking.rows[0];
    assert_ne!(row.position, first.tracking.rows[0].position);
    assert_eq!(row.position, public.resident(row.id).unwrap().position);
    assert!(w
        .private_snapshot(1, &stale)
        .unwrap_err()
        .to_string()
        .contains("ResidentMismatch"));
    assert!(fresh
        .validate_for(1, 1, first.elapsed_ticks, &public, w.registry)
        .is_err());
    let mut broken = fresh.clone();
    broken.tracking.total = 0;
    assert!(rmp_serde::to_vec(&broken).is_err());
    let mut wire = rmp_serde::to_vec(&fresh).unwrap();
    wire.pop();
    assert!(rmp_serde::from_slice::<PrivateSnapshot>(&wire).is_err());
    assert_eq!(read(&mut w, 1), fresh);
    // Even without a tracking row, the open panel must match this patrol.
    view(&mut w, 1, resident(0));
    let tail = seek(&mut w, page(1, 1, Some(u32::MAX)));
    assert!(tail.tracking.rows.is_empty() && tail.selection.is_some());
    assert!(w.private_snapshot(1, &stale).is_err());
    assert_eq!(read(&mut w, 1), tail);
}

#[test]
fn forged_late_and_replayed_pages_preserve_both_owners_and_input_order() {
    let (mut w, _one) = room(2);
    let _two = login(&mut w, 2);
    accept(&mut w, 1, resident(0));
    accept(&mut w, 2, resident(1));
    vehicle(&mut w, 1, VehicleAction::Close, true);
    vehicle(&mut w, 2, VehicleAction::Inspect { id: 77 }, false);
    let a = seek(&mut w, page(1, 7, Some(0)));
    let b = seek(&mut w, page(2, 7, None));
    assert_eq!(ids(&a), [resident(0)]);
    assert_eq!(ids(&b), [resident(1)]);
    assert_eq!(a.receipt.as_ref().unwrap().player_id, 1);
    assert_eq!(b.receipt.as_ref().unwrap().player_id, 2);
    assert!(a.vehicle_result.as_ref().unwrap().success);
    assert!(!b.vehicle_result.as_ref().unwrap().success);
    let facts = w.frontier_snapshot().unwrap();
    let bag = w.players[&1].character.inventory.clone();
    let _ = w.take_survival_dirty();
    w.input_for_life(1, 1, 1, PlayerInput::default()).unwrap();
    let other = page(1, 8, Some(u32::MAX));
    for r in [
        PageRequest {
            generation: 2,
            ..other
        },
        PageRequest {
            player_id: 2,
            ..other
        },
        page(1, 0, None),
        page(1, i64::MAX as u64 + 1, None),
        page(1, u64::MAX, None),
        page(1, 7, None),
        page(1, 6, None),
    ] {
        w.tracking_request(1, r).unwrap();
        assert_eq!(read(&mut w, 1), a);
        assert_eq!(read(&mut w, 2), b);
    }
    let latest = seek(&mut w, other);
    assert_eq!(latest.receipt, a.receipt);
    assert_eq!(latest.vehicle_result, a.vehicle_result);
    assert_eq!(latest.selection, a.selection);
    assert!(latest.tracking.rows.is_empty());
    assert_eq!(w.frontier_snapshot().unwrap(), facts);
    assert_eq!(w.players[&1].character.inventory, bag);
    assert!(!w.take_survival_dirty());
    assert_eq!(w.players[&1].connection.inputs.snapshot_seq(), 0);
    w.input_for_life(1, 1, 2, PlayerInput::default()).unwrap();
    w.players
        .get_mut(&1)
        .unwrap()
        .connection
        .inputs
        .execute(PlayerInput::default(), |_| {});
    assert_eq!(w.players[&1].connection.inputs.snapshot_seq(), 1);
    seek(&mut w, page(1, i64::MAX as u64, None));
}
