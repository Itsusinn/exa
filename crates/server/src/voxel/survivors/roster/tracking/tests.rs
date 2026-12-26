use super::*;
use crate::voxel::survivors::{
    patrol::Local,
    roster::{Action, External},
};
use crate::voxel::test_fixture::residents::{plan, room};
use exa_model::{
    community::Faction,
    relief::{DELIVERY_TICKS, SUPPLY_TICKS},
};
use exa_protocol::{CharacterLife, FurnitureKind};
use exa_simulation::grid::Grid;
use std::collections::BTreeMap;

mod delivery;

const SEED: u64 = 12345;
const A: Uuid = [7; 16];
const B: Uuid = [8; 16];
const FREE: External<'static> = External {
    other_entities: 2,
    taken: &|_, _| false,
    occupied: &|_| false,
};

fn clock(tick: u64) -> WorldClock {
    serde_json::from_value(tick.into()).unwrap()
}

fn lives() -> BTreeMap<Uuid, CharacterLife> {
    BTreeMap::from([A, B].map(|uuid| (uuid, CharacterLife::default())))
}

fn who(uuid: Uuid) -> Character {
    Character::new(uuid, 1).unwrap()
}

// C1b's synthetic indoor room, repeated across distant columns. Create in
// reverse order. All production identities, revisions and claims start here.
fn setup<const N: usize>() -> (Roster, Grid, [u32; N]) {
    let mut roster = Roster::from_current_lives(SEED, clock(0), &lives()).unwrap();
    let mut terrain = Grid::unknown();
    let mut ids = [0; N];
    for i in (0..N).rev() {
        let column = [i as i32 * 16 - 20, -2];
        let kind = if i < N.div_ceil(2) {
            FurnitureKind::MedicalCabinet
        } else {
            FurnitureKind::Toolbox
        };
        let (staged, anchor) = room(column, kind);
        let plan = plan(&terrain, &staged, &anchor);
        let target = plan.candidates()[0].identity();
        roster.create(&plan, target, clock(0), FREE).unwrap();
        ids[i] = target.network_id;
        terrain.blocks.extend(staged.blocks);
    }
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    (roster, terrain, ids)
}

fn accept(roster: &mut Roster, tick: u64, id: u32, owner: Character) {
    let time = clock(tick);
    let panel = roster.panel(time, id, owner).unwrap();
    let action = Action::Accept(panel.ledger.fields().serial);
    let prepared = roster.prepare(time, owner, panel, action).unwrap();
    roster.commit(time, owner, prepared).unwrap();
}

fn page(roster: &Roster, tick: u64, after: Option<u32>, limit: Option<usize>) -> TrackingPage {
    roster
        .tracking_page(clock(tick), A, who(A), after, limit)
        .unwrap()
}

fn ids_of(page: &TrackingPage) -> Vec<u32> {
    page.rows.iter().map(|row| row.id).collect()
}

#[test]
fn remote_claims_page_in_id_order_without_capping_acceptance() {
    let (mut r, _, ids) = setup::<35>();
    let empty = page(&r, 0, None, None);
    assert_eq!(
        (empty.total, empty.rows.len(), empty.next_after),
        (0, 0, None)
    );
    for limit in [0, 17, usize::MAX] {
        assert_eq!(
            r.tracking_page(clock(0), A, who(A), None, Some(limit)),
            Err(Error::Capacity)
        );
    }
    for &id in ids.iter().rev() {
        accept(&mut r, 1, id, who(A));
    }
    let nearest = r.patrol(ids[0]).unwrap().facts().identity.home;
    assert_eq!(r.nearby([nearest]), vec![ids[0]]);
    let first = page(&r, 1, None, None);
    assert_eq!(ids_of(&first), ids[..16]);
    assert_eq!(first.next_after, Some(ids[15]));
    assert_eq!(page(&r, 1, Some(0), Some(16)), first);
    let second = page(&r, 1, first.next_after, None);
    assert_eq!(ids_of(&second), ids[16..32]);
    assert_eq!(second.next_after, Some(ids[31]));
    let last = page(&r, 1, second.next_after, Some(3));
    assert_eq!(ids_of(&last), ids[32..]);
    assert_eq!(last.next_after, None);
    for p in [&first, &second, &last] {
        assert_eq!((p.total, p.tick), (35, 1));
        for row in &p.rows {
            let facts = r.patrol(row.id).unwrap().facts();
            assert_eq!(row.position, facts.position);
            assert_eq!(row.faction, facts.identity.faction as u8);
            assert_eq!((row.generation, row.serial, row.quantity), (1, 1, 2));
            assert_eq!((row.tick, row.deadline), (1, DELIVERY_TICKS + 1));
            row.validate().unwrap();
        }
    }
    assert_eq!(first.rows[0].faction, Faction::ValleyAid as u8);
    assert_eq!(last.rows[0].faction, Faction::RoadCrew as u8);
    assert_eq!(ids_of(&page(&r, 1, Some(ids[31] + 1), None)), ids[32..]);
    for cursor in [ids[34], u32::MAX] {
        let tail = page(&r, 1, Some(cursor), None);
        assert_eq!(
            (tail.total, tail.rows.len(), tail.next_after),
            (35, 0, None)
        );
    }
}

#[test]
fn lazy_ledgers_and_latest_patrol_survive_repeated_reads_and_restore() {
    let (mut r, terrain, [id, far]) = setup::<2>();
    // Skip the original notice, then cross another supply boundary asleep.
    let accepted = SUPPLY_TICKS;
    accept(&mut r, accepted, id, who(A));
    accept(&mut r, accepted, far, who(A));
    let old = page(&r, accepted, None, None);
    let local = Local {
        grid: &terrain,
        players: &[],
        others: &[],
        vehicles: &[],
    };
    for tick in 50_000..50_035 {
        r.step(id, tick, &local).unwrap();
    }
    let now = 2 * SUPPLY_TICKS;
    r.advance(clock(now)).unwrap();
    let before = r.snapshot(clock(now), &lives()).unwrap();
    assert!(before.residents.iter().all(|entry| entry.tick == accepted));
    let claims = r.claims.clone();
    let deadlines = r.deadlines.clone();
    let handles = r.ids.clone();
    let uuids = r.uuids.clone();
    let current = page(&r, now, None, None);
    assert_eq!(ids_of(&current), [id, far]);
    assert_ne!(current.rows[0].position, old.rows[0].position);
    assert_eq!(
        current.rows[0].position,
        r.patrol(id).unwrap().facts().position
    );
    assert_eq!(current.rows[1].position, old.rows[1].position);
    assert_eq!(current.tick, now);
    for row in &current.rows {
        assert_eq!(
            (row.serial, row.tick, row.deadline),
            (2, now, accepted + DELIVERY_TICKS)
        );
    }
    assert_eq!(current, page(&r, now, None, None));
    assert_eq!(before, r.snapshot(clock(now), &lives()).unwrap());
    assert_eq!(r.claims, claims);
    assert_eq!(r.deadlines, deadlines);
    assert_eq!(r.ids, handles);
    assert_eq!(r.uuids, uuids);
    assert_eq!(r.read(id).unwrap().last_step, Some(50_034));
    let restored = Roster::restore(SEED, clock(now), &lives(), &before, &terrain, FREE).unwrap();
    assert_eq!(current, page(&restored, now, None, None));
    assert_eq!(restored.claims, claims);
    assert_eq!(restored.deadlines, deadlines);
    assert_eq!(before, restored.snapshot(clock(now), &lives()).unwrap());
}

#[test]
fn only_advance_charges_expiry_and_a_removed_cursor_still_seeks() {
    let (mut r, _, [first, second, third]) = setup::<3>();
    accept(&mut r, 0, first, who(A));
    accept(&mut r, 1, second, who(A));
    accept(&mut r, 2, third, who(A));
    let due = DELIVERY_TICKS;
    r.advance(clock(due - 1)).unwrap();
    let last = page(&r, due - 1, None, Some(1));
    assert_eq!(
        (last.total, last.next_after, last.rows[0].deadline),
        (3, Some(first), due)
    );
    for wrong in [due - 2, due] {
        assert_eq!(
            r.tracking_page(clock(wrong), A, who(A), None, None),
            Err(Error::InvalidClock)
        );
    }
    assert_eq!(last, page(&r, due - 1, None, Some(1)));
    r.advance(clock(due)).unwrap();
    let tail = page(&r, due, last.next_after, None);
    assert_eq!(ids_of(&tail), [second, third]);
    assert_eq!(tail.total, 2);
    assert_eq!((tail.scores.valley_aid, tail.scores.road_crew), (-1, 0));
    let saved = r.snapshot(clock(due), &lives()).unwrap();
    r.advance(clock(due)).unwrap();
    assert_eq!(tail, page(&r, due, None, None));
    assert_eq!(saved, r.snapshot(clock(due), &lives()).unwrap());
    r.advance(clock(due + 2)).unwrap();
    let done = page(&r, due + 2, last.next_after, None);
    assert_eq!((done.total, done.rows.len(), done.next_after), (0, 0, None));
    assert_eq!((done.scores.valley_aid, done.scores.road_crew), (-2, -1));
}

#[test]
fn login_and_living_generation_are_required_even_for_empty_tails() {
    let (mut r, _, [first, other, later]) = setup::<3>();
    let (a, b, now) = (who(A), who(B), clock(0));
    accept(&mut r, 0, first, a);
    accept(&mut r, 0, other, b);
    assert_eq!(ids_of(&page(&r, 0, None, None)), [first]);
    let theirs = r.tracking_page(now, B, b, Some(first), None).unwrap();
    assert_eq!(ids_of(&theirs), [other]);
    assert_eq!(theirs.total, 1);
    for (login, owner) in [
        (A, b),
        (B, a),
        (A, Character::new(A, 2).unwrap()),
        ([9; 16], who([9; 16])),
    ] {
        assert_eq!(
            r.tracking_page(now, login, owner, Some(u32::MAX), None),
            Err(Error::InvalidLife)
        );
    }
    r.retire(now, a).unwrap();
    assert_eq!(
        r.tracking_page(now, A, a, None, None),
        Err(Error::InvalidLife)
    );
    let next = r
        .start_life(
            A,
            CharacterLife {
                generation: 2,
                died_at: None,
            },
        )
        .unwrap();
    assert_eq!(
        r.tracking_page(now, A, a, None, None),
        Err(Error::InvalidLife)
    );
    let fresh = r.tracking_page(now, A, next, None, None).unwrap();
    assert_eq!(fresh.total, 0);
    assert_eq!(
        fresh.scores,
        Scores {
            generation: 2,
            valley_aid: 0,
            road_crew: 0
        }
    );
    accept(&mut r, 0, later, next);
    let mine = r.tracking_page(now, A, next, Some(other), None).unwrap();
    assert_eq!(ids_of(&mine), [later]);
    assert_eq!(mine.rows[0].generation, 2);
    assert_eq!(r.tracking_page(now, B, b, None, None).unwrap(), theirs);
}

#[test]
fn reject_inconsistent_rows_including_lookahead_without_scanning_the_tail() {
    let (mut r, _, [first, second, third]) = setup::<3>();
    for id in [first, second, third] {
        accept(&mut r, 0, id, who(A));
    }
    let one = page(&r, 0, None, Some(1));
    // Deliberate internal corruption only in this test. The third record
    // is outside the first page's one-row lookahead.
    let revision = r.read(third).unwrap().revision;
    r.write(third).revision = 1;
    assert_eq!(page(&r, 0, None, Some(1)), one);
    assert_eq!(
        r.tracking_page(clock(0), A, who(A), one.next_after, Some(1)),
        Err(Error::InvalidRevision)
    );
    let read = |roster: &Roster| roster.tracking_page(clock(0), A, who(A), None, None);
    assert_eq!(read(&r), Err(Error::InvalidRevision));
    r.write(third).revision = revision;
    r.deadlines.remove(&(DELIVERY_TICKS, third));
    r.deadlines.insert((DELIVERY_TICKS + 1, third));
    assert_eq!(read(&r), Err(Error::Stale));
    r.deadlines.remove(&(DELIVERY_TICKS + 1, third));
    r.deadlines.insert((DELIVERY_TICKS, third));
    let original = r.ids[&third];
    r.ids.insert(third, r.ids[&second]);
    assert_eq!(read(&r), Err(Error::InvalidPatrol));
    r.ids.insert(third, original);
    r.world.despawn(original).unwrap();
    assert_eq!(read(&r), Err(Error::Stale));
}

#[test]
fn notice_and_page_reject_the_same_invalid_lookahead_and_recover_without_settling() {
    let (mut r, _, [first, second]) = setup::<2>();
    for id in [first, second] {
        accept(&mut r, 0, id, who(A));
    }
    let row = r.public_resident(second, 7).unwrap();
    let uuid = r.patrol(second).unwrap().facts().identity.uuid;
    let page_at = |r: &Roster, tick| r.tracking_page(clock(tick), A, who(A), None, Some(1));
    let notice_at = |r: &Roster, tick| r.notice(clock(tick), &row, 7);
    let before = page_at(&r, 0).unwrap();
    assert_eq!(before.next_after, Some(first));
    let notice = notice_at(&r, 0).unwrap();
    let state = r.snapshot(clock(0), &lives()).unwrap();

    r.uuids.remove(&uuid);
    for (tick, error) in [(1, Error::InvalidClock), (0, Error::InvalidPatrol)] {
        assert_eq!(page_at(&r, tick), Err(error));
        assert_eq!(notice_at(&r, tick), Err(error));
    }
    let other = r.public_resident(first, 7).unwrap();
    assert!(r.notice(clock(0), &other, 7).is_ok());
    r.uuids.insert(uuid);

    let wrong = r.world.spawn((0u32,));
    let original = r.ids.insert(second, wrong).unwrap();
    assert_eq!(page_at(&r, 0), Err(Error::Stale));
    assert_eq!(notice_at(&r, 0), Err(Error::Stale));
    r.ids.insert(second, original);
    r.world.despawn(wrong).unwrap();
    assert_eq!(page_at(&r, 0).unwrap(), before);
    assert_eq!(notice_at(&r, 0).unwrap(), notice);
    assert_eq!(r.snapshot(clock(0), &lives()).unwrap(), state);
}

#[test]
fn conflicting_claims_and_unsettled_deadlines_never_return_partial_results() {
    let (mut r, _, [mine, theirs]) = setup::<2>();
    accept(&mut r, 0, mine, who(A));
    accept(&mut r, 0, theirs, who(B));
    // Deliberately contradict the owner index, then simulate a missed deadline.
    r.claims.get_mut(&who(A)).unwrap().insert(theirs);
    assert_eq!(
        r.tracking_page(clock(0), A, who(A), None, None),
        Err(Error::Stale)
    );
    r.claims.get_mut(&who(A)).unwrap().remove(&theirs);
    r.now = DELIVERY_TICKS;
    let before = r.snapshot(clock(r.now), &lives()).unwrap();
    assert!(r
        .tracking_page(clock(r.now), A, who(A), None, None)
        .is_err());
    assert_eq!(before, r.snapshot(clock(r.now), &lives()).unwrap());
    assert_eq!(r.pending(who(A)).collect::<Vec<_>>(), [mine]);
}

#[test]
fn private_display_rejects_out_of_range_time_even_without_rows() {
    let (mut r, _, [id]) = setup::<1>();
    let too_late = i64::MAX as u64 + 1;
    r.advance(clock(too_late)).unwrap();
    assert_eq!(
        r.tracking_page(clock(too_late), A, who(A), Some(id), None),
        Err(Error::InvalidClock)
    );
}
