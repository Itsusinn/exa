use super::*;
use crate::voxel::test_fixture::residents::{plan, room};
use exa_model::relief::DELIVERY_TICKS;
use exa_protocol::FurnitureKind;
use exa_simulation::grid::Grid;

const A: Uuid = [7; 16];
const B: Uuid = [8; 16];
const SEED: u64 = 12345;
const FREE: External<'static> = External {
    other_entities: 0,
    taken: &|_, _| false,
    occupied: &|_| false,
};

fn clock(tick: u64) -> WorldClock {
    serde_json::from_value(tick.into()).unwrap()
}

fn lives() -> BTreeMap<Uuid, CharacterLife> {
    BTreeMap::from([A, B].map(|uuid| (uuid, CharacterLife::default())))
}

fn setup() -> (Roster, Grid, [u32; 5]) {
    let mut r = Roster::from_current_lives(SEED, clock(0), &lives()).unwrap();
    let mut terrain = Grid::unknown();
    let ids = std::array::from_fn(|i| {
        let kind = if i < 3 {
            FurnitureKind::MedicalCabinet
        } else {
            FurnitureKind::Toolbox
        };
        let (staged, anchor) = room([i as i32 - 3, -2], kind);
        let site = plan(&terrain, &staged, &anchor);
        let target = site.candidates()[0].identity();
        r.create(&site, target, clock(0), FREE).unwrap();
        terrain.blocks.extend(staged.blocks);
        target.network_id
    });
    assert!(ids.windows(2).all(|w| w[0] < w[1]));
    (r, terrain, ids)
}

fn who(uuid: Uuid) -> Character {
    Character::new(uuid, 1).unwrap()
}

fn accept(r: &mut Roster, tick: u64, id: u32, owner: Character) {
    let time = clock(tick);
    let view = r.panel(time, id, owner).unwrap();
    let prepared = r.prepare(time, owner, view, Action::Accept(1)).unwrap();
    r.commit(time, owner, prepared).unwrap();
}

fn scores(r: &Roster, owner: Character) -> [i8; 2] {
    let reputation = r.standing(owner).unwrap().reputation;
    [Faction::ValleyAid, Faction::RoadCrew].map(|f| reputation.score(f))
}

#[test]
fn tied_defaults_fold_interleaved_owners_and_restore_only_the_due_prefix() {
    let (mut r, terrain, [first, other, second, road, later]) = setup();
    let (a, b) = (who(A), who(B));
    for (id, owner) in [(road, a), (second, a), (other, b), (first, a)] {
        accept(&mut r, 0, id, owner);
    }
    accept(&mut r, 1, later, b);
    let before = clock(DELIVERY_TICKS - 1);
    r.advance(before).unwrap();
    let mut saved = r.snapshot(before, &lives()).unwrap();
    assert_eq!(r.pending(a).collect::<Vec<_>>(), [first, second, road]);
    assert_eq!(r.pending(b).collect::<Vec<_>>(), [other, later]);
    let due = clock(DELIVERY_TICKS);
    saved.as_of = DELIVERY_TICKS;
    saved.residents.reverse();
    let restored = Roster::restore(SEED, due, &lives(), &saved, &terrain, FREE).unwrap();

    r.advance(due).unwrap();
    assert_eq!(scores(&r, a), [-2, -1]);
    assert_eq!(scores(&r, b), [-1, 0]);
    assert_eq!(r.claims, HashMap::from([(b, BTreeSet::from([later]))]));
    assert_eq!(r.deadlines, BTreeSet::from([(DELIVERY_TICKS + 1, later)]));
    assert_eq!(r.read(later).unwrap().ledger.fields().tick, 1);
    assert_eq!(restored.claims, r.claims);
    assert_eq!(restored.deadlines, r.deadlines);
    assert_eq!(
        restored.snapshot(due, &lives()).unwrap(),
        r.snapshot(due, &lives()).unwrap()
    );
    r.advance(clock(DELIVERY_TICKS + 1)).unwrap();
    assert_eq!(scores(&r, b), [-1, -1]);
    assert!(r.claims.is_empty() && r.deadlines.is_empty());
}

#[test]
fn last_revision_failure_rolls_back_every_deadline_and_allows_one_retry() {
    let (mut r, _, [last, first, second, third, fourth]) = setup();
    let (a, b) = (who(A), who(B));
    for (id, owner) in [(first, a), (second, b), (third, a), (fourth, b)] {
        accept(&mut r, 0, id, owner);
    }
    // The smallest ID is last in deadline order.
    accept(&mut r, 1, last, b);
    let revision = r.read(last).unwrap().revision;
    r.write(last).revision = u64::MAX - 1;
    let before = r.snapshot(clock(1), &lives()).unwrap();
    let claims = r.claims.clone();
    let deadlines = r.deadlines.clone();
    let due = clock(DELIVERY_TICKS + 1);
    assert_eq!(r.advance(due), Err(Error::InvalidRevision));
    assert_eq!(r.snapshot(clock(1), &lives()).unwrap(), before);
    assert_eq!(r.claims, claims);
    assert_eq!(r.deadlines, deadlines);

    r.write(last).revision = revision;
    r.advance(due).unwrap();
    let settled = r.snapshot(due, &lives()).unwrap();
    assert!(settled.residents.iter().all(|v| v.revision == revision + 1));
    assert_eq!(scores(&r, a), [-1, -1]);
    assert_eq!(scores(&r, b), [-2, -1]);
    assert!(r.claims.is_empty() && r.deadlines.is_empty());
    r.advance(due).unwrap();
    assert_eq!(r.snapshot(due, &lives()).unwrap(), settled);
}

#[test]
fn failed_retirement_keeps_calendar_defaults_and_retries_only_pending_claims() {
    let (mut r, _, [due_a, pending, due_b, last, other]) = setup();
    let (a, b) = (who(A), who(B));
    accept(&mut r, 0, due_a, a);
    accept(&mut r, 0, due_b, b);
    accept(&mut r, 1, pending, a);
    accept(&mut r, 1, last, a);
    accept(&mut r, 1, other, b);
    let due = clock(DELIVERY_TICKS);
    let revision = r.read(last).unwrap().revision;
    r.write(last).revision = u64::MAX - 1;
    let untouched = [pending, last, other].map(|id| ResidentRecord::from(r.read(id).unwrap()));

    assert_eq!(r.retire(due, a), Err(Error::InvalidRevision));
    assert_eq!(r.now, DELIVERY_TICKS);
    assert_eq!(r.check_life(A, CharacterLife::default()), Ok(a));
    assert_eq!(scores(&r, a), [-1, 0]);
    assert_eq!(scores(&r, b), [-1, 0]);
    assert_eq!(
        [pending, last, other].map(|id| ResidentRecord::from(r.read(id).unwrap())),
        untouched
    );
    assert_eq!(r.pending(a).collect::<Vec<_>>(), [pending, last]);
    assert_eq!(r.pending(b).collect::<Vec<_>>(), [other]);
    assert_eq!(
        r.deadlines,
        BTreeSet::from([pending, last, other].map(|id| (DELIVERY_TICKS + 1, id)))
    );
    let settled = [due_a, due_b].map(|id| ResidentRecord::from(r.read(id).unwrap()));

    r.write(last).revision = revision;
    r.retire(due, a).unwrap();
    assert_eq!(r.retire(due, a), Err(Error::InvalidLife));
    assert_eq!(scores(&r, a), [-2, -1]);
    assert_eq!(scores(&r, b), [-1, 0]);
    assert_eq!(
        [due_a, due_b].map(|id| ResidentRecord::from(r.read(id).unwrap())),
        settled
    );
    assert_eq!(r.claims, HashMap::from([(b, BTreeSet::from([other]))]));
    assert_eq!(r.deadlines, BTreeSet::from([(DELIVERY_TICKS + 1, other)]));
    assert_eq!(r.living(a), Err(Error::InvalidLife));
    let retired = CharacterLife {
        generation: 1,
        died_at: Some(due),
    };
    assert_eq!(r.check_life(A, retired), Ok(a));
    let successor = r
        .start_life(
            A,
            CharacterLife {
                generation: 2,
                died_at: None,
            },
        )
        .unwrap();
    assert_eq!(r.check_life(A, retired), Err(Error::InvalidLife));
    assert_eq!(
        r.retire(clock(DELIVERY_TICKS + 1), a),
        Err(Error::InvalidLife)
    );
    assert_eq!(scores(&r, successor), [0, 0]);
    assert_eq!(scores(&r, b), [-1, -1]);
    assert!(r.claims.is_empty() && r.deadlines.is_empty());
}

#[test]
fn future_quote_is_stale_and_tick_only_refresh_requires_a_new_preparation() {
    let (mut r, _, [id, ..]) = setup();
    let owner = who(A);
    let displayed = r.panel(clock(0), id, owner).unwrap();
    let future = Panel {
        ledger: displayed.ledger.advance(2, None).unwrap().after,
        ..displayed
    };
    let action = Action::Accept(1);
    assert!(matches!(
        r.prepare(clock(1), owner, future, action),
        Err(Error::Stale)
    ));
    let early = r.prepare(clock(1), owner, displayed, action).unwrap();
    assert_eq!(early.source().ledger.fields().tick, 1);
    assert_eq!(r.commit(clock(2), owner, early), Err(Error::Stale));
    assert!(r.claims.is_empty() && r.deadlines.is_empty());
    let fresh = r.prepare(clock(2), owner, displayed, action).unwrap();
    r.commit(clock(2), owner, fresh).unwrap();
    assert_eq!(r.deadlines, BTreeSet::from([(DELIVERY_TICKS + 2, id)]));
}

#[test]
fn errors_follow_deadline_then_id_even_when_a_later_index_is_stale() {
    let (mut r, _, [first, second, ..]) = setup();
    accept(&mut r, 0, second, who(B));
    accept(&mut r, 0, first, who(A));
    let revision = r.read(second).unwrap().revision;
    r.profiles.get_mut(&A).unwrap().dead = true;
    r.write(second).revision = u64::MAX - 1;
    let later = (DELIVERY_TICKS + 1, 0);
    r.deadlines.insert(later);
    let due = clock(later.0);
    assert_eq!(r.advance(due), Err(Error::InvalidLife));
    r.profiles.get_mut(&A).unwrap().dead = false;
    assert_eq!(r.advance(due), Err(Error::InvalidRevision));
    r.write(second).revision = revision;
    let before = r.snapshot(clock(0), &lives()).unwrap();
    assert_eq!(r.advance(due), Err(Error::Stale));
    assert_eq!(r.snapshot(clock(0), &lives()).unwrap(), before);
    assert!(r.deadlines.remove(&later));
    r.advance(due).unwrap();
    assert_eq!(scores(&r, who(A)), [-1, 0]);
    assert_eq!(scores(&r, who(B)), [-1, 0]);
    assert!(r.claims.is_empty() && r.deadlines.is_empty());
}

#[test]
fn full_roster_allows_only_an_exact_successor_in_an_existing_slot() {
    let current = (1..=MAX_PROFILES as u128)
        .map(|i| (i.to_be_bytes(), CharacterLife::default()))
        .collect();
    let mut r = Roster::from_current_lives(SEED, clock(0), &current).unwrap();
    let uuid = 1_u128.to_be_bytes();
    let successor = CharacterLife {
        generation: 2,
        died_at: None,
    };
    assert_eq!(r.start_life(A, successor), Err(Error::InvalidLife));
    assert_eq!(
        r.start_life(A, CharacterLife::default()),
        Err(Error::Capacity)
    );
    assert_eq!(r.start_life(uuid, successor), Err(Error::InvalidLife));
    r.retire(clock(0), who(uuid)).unwrap();
    let next = r.start_life(uuid, successor).unwrap();
    assert_eq!(r.profiles.len(), MAX_PROFILES);
    assert_eq!(r.check_life(uuid, successor), Ok(next));
    assert_eq!(r.standing(who(uuid)), None);
    assert_eq!(r.start_life(uuid, successor), Err(Error::InvalidLife));
}
