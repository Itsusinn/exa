use super::*;
use crate::community::{PanelKey, Resident};
use exa_model::{
    community::{Faction, Reputation, Stock},
    relief::{Character, Relief, Standing},
};

mod context;
mod encoding;

const PLAYER: u32 = i32::MAX as u32;
const LIFE: u32 = u32::MAX;
const NOW: u64 = (1 << 53) + 1;
const BASE: u32 = 0x8280_0800;
const LAST: u32 = 0x83ff_ffff;

fn me() -> Standing {
    Standing {
        owner: Character::new([0xa7; 16], LIFE).unwrap(),
        reputation: Reputation::from_scores(1, -2).unwrap(),
    }
}

fn person(id: u32) -> Resident {
    let pos = |n: u32| ((n & 0xfff) as i32 - 2048) as f32 * 16. + 2.;
    Resident {
        id,
        faction: if id >> 24 == 0x82 { 1 } else { 2 },
        position: [pos(id >> 12), 26., pos(id)],
        yaw: 0.,
        greeting: false,
    }
}

fn claim(id: u32, owner: Character) -> Relief {
    let faction = if id >> 24 == 0x82 {
        Faction::ValleyAid
    } else {
        Faction::RoadCrew
    };
    Relief::new(Stock::new(faction), NOW)
        .unwrap()
        .accept(NOW, 1, owner)
        .unwrap()
}

fn panel(id: u32, ledger: Relief, actor: Standing) -> Selection {
    Selection::Resident(
        Panel::from_ledger(
            PanelKey {
                id,
                token: MAX,
                revision: 2,
            },
            ledger,
            actor,
        )
        .unwrap(),
    )
}

fn row(id: u32) -> Tracking {
    Tracking::from_ledger(id, person(id).position, claim(id, me().owner), me().owner).unwrap()
}

fn snapshot(first: u32, count: u32) -> PrivateSnapshot {
    PrivateSnapshot {
        player_id: PLAYER,
        generation: LIFE,
        elapsed_ticks: NOW,
        scores: me().into(),
        tracking: TrackingPage {
            total: count,
            rows: (first..first + count).map(row).collect(),
            ..Default::default()
        },
        selection: None,
        receipt: None,
        vehicle_result: None,
    }
}

fn roundtrip(s: &PrivateSnapshot) -> Vec<u8> {
    s.validate().unwrap();
    let bytes = rmp_serde::to_vec(s).unwrap();
    assert_eq!(
        &rmp_serde::from_slice::<PrivateSnapshot>(&bytes).unwrap(),
        s
    );
    bytes
}

// Bypass the enclosing encoder only, to exercise receive-side validation too.
fn reject(s: &PrivateSnapshot, error: Error) {
    assert_eq!(s.validate(), Err(error));
    assert!(rmp_serde::to_vec(s).is_err());
    let p = &s.tracking;
    let raw = rmp_serde::to_vec(&(
        s.player_id,
        s.generation,
        s.elapsed_ticks,
        s.scores,
        (p.request_id, p.after, p.total, &p.rows, p.next_after),
        &s.selection,
        &s.receipt,
        &s.vehicle_result,
    ))
    .unwrap();
    assert!(rmp_serde::from_slice::<PrivateSnapshot>(&raw).is_err());
}

#[test]
fn first_middle_full_last_short_last_and_reset_are_live_pages() {
    let mut first = snapshot(BASE, 16);
    roundtrip(&first);
    first.tracking.total = 34;
    first.tracking.next_after = Some(BASE + 15);
    roundtrip(&first);

    let mut middle = snapshot(BASE + 16, 16);
    middle.tracking.request_id = 1;
    middle.tracking.after = first.tracking.next_after;
    middle.tracking.total = 34;
    middle.tracking.next_after = Some(BASE + 31);
    let reply: PrivateSnapshot = rmp_serde::from_slice(&roundtrip(&middle)).unwrap();
    let request = PageRequest {
        player_id: PLAYER,
        generation: LIFE,
        request_id: 1,
        after: first.tracking.next_after,
    };
    assert!(reply.echoes(&request));
    assert!(!first.echoes(&request));
    for wrong in [
        PageRequest {
            player_id: PLAYER - 1,
            ..request
        },
        PageRequest {
            generation: LIFE - 1,
            ..request
        },
        PageRequest {
            request_id: 2,
            ..request
        },
        PageRequest {
            after: None,
            ..request
        },
        PageRequest {
            after: Some(BASE),
            ..request
        },
    ] {
        wrong.validate().unwrap();
        assert!(!reply.echoes(&wrong));
    }
    let mut tail = snapshot(BASE + 32, 2);
    tail.tracking.request_id = 2;
    tail.tracking.after = middle.tracking.next_after;
    tail.tracking.total = 34;
    roundtrip(&tail);
    // Even an entire page of unseen earlier claims may have disappeared.
    tail.tracking.total = 2;
    roundtrip(&tail);
    middle.tracking.next_after = None;
    middle.tracking.total = 32;
    roundtrip(&middle);
    first.tracking.request_id = MAX;
    first.tracking.total = MAX_TRACKING_TOTAL;
    roundtrip(&first);
    assert!(first.echoes(&PageRequest {
        request_id: MAX,
        after: None,
        ..request
    }));
}

#[test]
fn exclusive_cursor_accepts_zero_missing_keys_and_empty_tails() {
    for after in [0, BASE - 1, BASE, u32::MAX] {
        let mut s = snapshot(BASE + 2, 0);
        s.tracking.request_id = MAX;
        s.tracking.after = Some(after);
        roundtrip(&s);
        s.tracking.total = 1;
        if after == 0 {
            reject(&s, Error::Page);
        } else {
            roundtrip(&s);
        }
        s.tracking.rows.push(row(BASE + 2));
        if after == u32::MAX {
            reject(&s, Error::Page);
        } else {
            roundtrip(&s);
        }
    }
}

#[test]
fn expired_and_delivered_claims_leave_no_stale_row_on_empty_tail() {
    let ledger = claim(BASE, me().owner);
    let expired = ledger
        .advance(ledger.deadline().unwrap(), Some(me()))
        .unwrap();
    let (deal, paid) = ledger.preview_delivery(NOW, 1, me()).unwrap();
    for (current, actor) in [
        (expired.after, expired.default.unwrap()),
        (deal.after, paid),
    ] {
        assert!(Tracking::from_ledger(BASE, person(BASE).position, current, actor.owner).is_err());
        let mut s = snapshot(BASE, 0);
        s.tracking.request_id = 1;
        s.tracking.after = Some(BASE);
        s.elapsed_ticks = current.fields().tick;
        s.scores = actor.into();
        s.selection = Some(panel(BASE, current, actor));
        roundtrip(&s);
    }
}

#[test]
fn count_cursor_order_and_continuation_are_checked_together() {
    let mut s = snapshot(BASE, 17);
    reject(&s, Error::Page);
    s.tracking.rows.pop();
    reject(&s, Error::Page);
    s.tracking.next_after = Some(BASE + 14);
    reject(&s, Error::Page);
    s.tracking.next_after = Some(BASE + 15);
    for total in [0, 15, 16, 10_001, u32::MAX] {
        s.tracking.total = total;
        reject(&s, Error::Page);
    }
    s.tracking.total = 17;
    s.tracking.after = Some(BASE);
    reject(&s, Error::Request);
    s.tracking.request_id = 1;
    reject(&s, Error::Page);
    s.tracking.after = None;
    s.tracking.rows.swap(0, 1);
    reject(&s, Error::Page);
    s.tracking.rows[0] = s.tracking.rows[1];
    reject(&s, Error::Page);

    let mut short = snapshot(BASE, 15);
    short.tracking.total = 16;
    short.tracking.next_after = Some(BASE + 14);
    reject(&short, Error::Page);
    let mut end = snapshot(LAST - 15, 16);
    roundtrip(&end);
    end.tracking.total = 17;
    end.tracking.next_after = Some(LAST);
    reject(&end, Error::Page);
    let mut tiny = snapshot(0x8200_0001, 1);
    tiny.tracking.request_id = 5;
    tiny.tracking.after = Some(0x8200_0000);
    tiny.tracking.total = 2;
    roundtrip(&tiny);
    tiny.tracking.total = 3;
    reject(&tiny, Error::Page);
}

#[test]
fn mine_can_be_on_an_earlier_or_later_page_but_not_missing_inside_coverage() {
    let mut s = snapshot(BASE + 2, 16);
    s.tracking.request_id = 9;
    s.tracking.after = Some(BASE);
    s.tracking.next_after = Some(BASE + 17);
    s.tracking.total = 18;
    for id in [BASE - 1, BASE, BASE + 2, BASE + 17, BASE + 18] {
        s.selection = Some(panel(id, claim(id, me().owner), me()));
        roundtrip(&s);
    }
    s.tracking.next_after = None;
    reject(&s, Error::Panel);
    s.selection = Some(panel(BASE + 1, claim(BASE + 1, me().owner), me()));
    reject(&s, Error::Panel);
    s.selection = Some(panel(BASE, claim(BASE, me().owner), me()));
    s.tracking.total = 16;
    reject(&s, Error::Page);
    s.tracking.total = 17;
    roundtrip(&s);
    s.tracking.next_after = Some(BASE + 17);
    reject(&s, Error::Page);
    s.tracking.rows.clear();
    s.tracking.next_after = None;
    s.tracking.total = 1;
    roundtrip(&s);
    s.tracking.total = 0;
    reject(&s, Error::Page);
}

#[test]
fn holder_and_terms_are_reconstructed_from_the_real_ledger() {
    let mut s = snapshot(BASE, 1);
    s.selection = Some(panel(BASE, claim(BASE, me().owner), me()));
    roundtrip(&s);
    let original = s.tracking.rows[0];
    for bad in [
        Tracking {
            serial: 2,
            ..original
        },
        Tracking {
            quantity: 3 - original.quantity,
            ..original
        },
        Tracking {
            deadline: original.deadline - 1,
            ..original
        },
    ] {
        bad.validate().unwrap();
        s.tracking.rows[0] = bad;
        reject(&s, Error::Panel);
    }
    s.tracking.rows[0] = original;
    let other = Character::new(me().owner.uuid(), LIFE - 1).unwrap();
    for ledger in [
        claim(BASE, other),
        Relief::new(Stock::new(Faction::ValleyAid), NOW).unwrap(),
    ] {
        s.selection = Some(panel(BASE, ledger, me()));
        reject(&s, Error::Panel);
        let mut empty = snapshot(BASE, 0);
        empty.selection = s.selection.clone();
        roundtrip(&empty);
    }
}

#[test]
fn another_holders_identity_never_changes_the_private_bytes() {
    let bytes = |other| {
        let mut s = snapshot(BASE, 0);
        s.selection = Some(panel(BASE, claim(BASE, other), me()));
        roundtrip(&s)
    };
    let same_login_previous_life = Character::new(me().owner.uuid(), LIFE - 1).unwrap();
    let different_login = Character::new([0xd3; 16], 1).unwrap();
    assert_eq!(bytes(same_login_previous_life), bytes(different_login));
}
