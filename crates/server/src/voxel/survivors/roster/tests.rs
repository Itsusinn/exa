use super::*;
use crate::voxel::test_fixture::residents::{plan, room};
use exa_model::{
    community::Offer,
    relief::{Phase, DELIVERY_TICKS, OFFER_TICKS, SUPPLY_TICKS},
};
use exa_protocol::{column_at, FurnitureKind};
use exa_simulation::grid::Grid;

const SEED: u64 = 12345;
const HOMES: [[i32; 2]; 3] = [[-2, -2], [-1, -2], [2, -2]];
const A: Uuid = [7; 16];
const B: Uuid = [8; 16];
const FREE: External<'static> = External {
    other_entities: 3,
    taken: &|_, _| false,
    occupied: &|_| false,
};

fn clock(ticks: u64) -> WorldClock {
    let mut value = WorldClock::default();
    for _ in 0..ticks {
        value.advance_tick();
    }
    value
}

fn lives() -> BTreeMap<Uuid, CharacterLife> {
    BTreeMap::from([(A, CharacterLife::default()), (B, CharacterLife::default())])
}

fn who(uuid: Uuid) -> Character {
    Character::new(uuid, 1).unwrap()
}

fn setup() -> (Roster, Grid, [u32; 3]) {
    setup_at(clock(0))
}

fn setup_at(created: WorldClock) -> (Roster, Grid, [u32; 3]) {
    let mut roster = Roster::from_current_lives(SEED, created, &lives()).unwrap();
    let mut terrain = Grid::unknown();
    for home in HOMES.into_iter().rev() {
        let kind = if home == HOMES[2] {
            FurnitureKind::Toolbox
        } else {
            FurnitureKind::MedicalCabinet
        };
        let (staged, anchor) = room(home, kind);
        let plan = plan(&terrain, &staged, &anchor);
        let identity = plan.candidates()[0].identity();
        roster.create(&plan, identity, created, FREE).unwrap();
        terrain.blocks.extend(staged.blocks);
    }
    let ids = roster.nearby(HOMES).try_into().unwrap();
    (roster, terrain, ids)
}

fn act(r: &mut Roster, time: WorldClock, id: u32, owner: Character, action: Action) {
    let view = r.panel(time, id, owner).unwrap();
    let candidate = r.prepare(time, owner, view, action).unwrap();
    r.commit(time, owner, candidate).unwrap();
}

fn score(r: &Roster, faction: Faction) -> i8 {
    r.standing(who(A)).unwrap().reputation.score(faction)
}

#[test]
fn create_rechecks_capacity_keys_lives_and_occupancy_before_publication() {
    let mut r = Roster::from_current_lives(SEED, clock(0), &lives()).unwrap();
    let known = Grid::unknown();
    let (staged, anchor) = room(HOMES[0], FurnitureKind::MedicalCabinet);
    let p = plan(&known, &staged, &anchor);
    let key = p.candidates()[0].identity();
    let denied = |n, _| n == key.network_id;
    let imported = |_, u| u == key.uuid;
    for ext in [
        External {
            other_entities: MAX_ENTITIES,
            ..FREE
        },
        External {
            taken: &denied,
            ..FREE
        },
        External {
            taken: &imported,
            ..FREE
        },
        External {
            occupied: &|_| true,
            ..FREE
        },
    ] {
        assert!(r.create(&p, key, clock(0), ext).is_err());
        assert!(r.is_empty());
        assert!(!r.taken(key.network_id, key.uuid));
    }
    assert!(r
        .create(
            &FirstExploration {
                known: &staged,
                ..p
            },
            key,
            clock(0),
            FREE
        )
        .is_err());
    r.create(
        &p,
        key,
        clock(0),
        External {
            other_entities: MAX_ENTITIES - 1,
            ..FREE
        },
    )
    .unwrap();
    let before = r.snapshot(clock(0), &lives()).unwrap();
    assert!(r.create(&p, key, clock(0), FREE).is_err());
    assert!(r.start_life(key.uuid, CharacterLife::default()).is_err());
    assert_eq!(before, r.snapshot(clock(0), &lives()).unwrap());
    let mut other = Roster::from_current_lives(SEED, clock(0), &lives()).unwrap();
    other
        .start_life(key.uuid, CharacterLife::default())
        .unwrap();
    assert!(other.create(&p, key, clock(0), FREE).is_err());
}

#[test]
fn indexed_and_wide_occupancy_agree_with_all_published_bodies() {
    let (roster, _, ids) = setup();
    let bodies = ids.map(|id| actor_bounds(roster.patrol(id).unwrap().facts().position));
    for (index, id) in ids.into_iter().enumerate() {
        let row = roster.public_resident(id, 0).unwrap();
        assert_eq!(row.id, id);
        assert_eq!(row.greeting, roster.greeting(id, 0));
        assert_eq!(actor_bounds(row.position), bodies[index]);
    }
    assert!(roster.public_resident(0, 0).is_none());
    for x in [-48., -32., -16., -1., 0., 32., 48.] {
        for width in [0.5, 4., 16., 64., 65_536.] {
            for y in [0., bodies[0].max[1], 127.] {
                let area = CollisionBox {
                    min: [x - width, y, -32.],
                    max: [x + width, y + 32., -16.],
                };
                assert_eq!(
                    roster.occupied(area),
                    bodies.iter().any(|b| area.overlaps(b))
                );
            }
        }
    }
    for b in bodies {
        let mut area = b;
        area.min[0] = b.max[0];
        area.max[0] += 0.125;
        assert!(!roster.occupied(area));
        area.min[0] = b.max[0].next_down();
        assert!(roster.occupied(area));
    }
    let empty = Roster::from_current_lives(SEED, clock(0), &lives()).unwrap();
    assert!(!empty.occupied(bodies[0]));
    for x in [f32::NAN, f32::INFINITY, bodies[0].max[0]] {
        let mut invalid = bodies[0];
        invalid.min[0] = x;
        assert!(empty.occupied(invalid));
    }
}

#[test]
fn sleep_keeps_index_and_full_patrol_without_invalidating_the_panel() {
    let (mut r, terrain, ids) = setup();
    let id = ids[0];
    assert!(ids[0] < ids[1] && ids[1] < ids[2]);
    assert_eq!(r.nearby([HOMES[2], HOMES[0], HOMES[2]]), vec![id, ids[2]]);
    assert!(r.nearby([[0, 0]]).is_empty());
    let old = r.panel(clock(0), id, who(A)).unwrap();
    assert_eq!(
        old.ledger,
        Relief::new(Stock::new(Faction::ValleyAid), 0).unwrap()
    );
    let start = r.patrol(id).unwrap().facts();
    r.advance(clock(50)).unwrap();
    assert!(r.occupied(actor_bounds(start.position)));
    assert_eq!(r.patrol(id).unwrap().facts(), start);
    let local = Local {
        grid: &terrain,
        players: &[],
        others: &[],
        vehicles: &[],
    };
    for tick in 50_000..50_035 {
        r.step(id, tick, &local).unwrap();
        assert_eq!(r.step(id, tick, &local), Err(Error::Stale));
        let p = r.patrol(id).unwrap().facts().position;
        assert_eq!(column_at(p), HOMES[0]);
        assert!(r.occupied(actor_bounds(p)));
    }
    assert_ne!(r.patrol(id).unwrap().facts().position, start.position);
    let prepared = r
        .prepare(clock(50), who(A), old, Action::Accept(1))
        .unwrap();
    r.commit(clock(50), who(A), prepared).unwrap();
    let saved = r.snapshot(clock(50), &lives()).unwrap();
    let mut resumed = Roster::restore(SEED, clock(50), &lives(), &saved, &terrain, FREE).unwrap();
    for tick in 50_035..50_110 {
        assert_eq!(r.step(id, tick, &local), resumed.step(id, tick, &local));
        assert_eq!(r.patrol(id), resumed.patrol(id));
    }
    assert_eq!(
        r.snapshot(clock(50), &lives()),
        resumed.snapshot(clock(50), &lives())
    );
}

#[test]
fn contested_claim_owner_serial_and_exact_tick_are_rechecked() {
    let (mut r, _, [id, ..]) = setup();
    let (a, b, t) = (who(A), who(B), clock(0));
    let first = r.panel(t, id, a).unwrap();
    let other = r.panel(t, id, b).unwrap();
    assert!(r.prepare(t, a, first, Action::Accept(0)).is_err());
    let claim = r.prepare(t, a, first, Action::Accept(1)).unwrap();
    let losing = r.prepare(t, b, other, Action::Accept(1)).unwrap();
    assert_eq!(claim.deal(), None);
    r.commit(t, a, claim).unwrap();
    let locked = r.snapshot(t, &lives()).unwrap();
    assert_eq!(r.commit(t, b, losing), Err(Error::Stale));
    assert!(r.prepare(t, b, other, Action::Accept(1)).is_err());
    let thief = r.panel(t, id, b).unwrap();
    assert!(matches!(
        r.prepare(t, b, thief, Action::Deliver(1)),
        Err(Error::Relief(relief::Error::WrongOwner))
    ));
    let current = r.panel(t, id, a).unwrap();
    let deliver = Action::Deliver(1);
    let candidate = r.prepare(t, a, current, deliver).unwrap();
    assert_eq!(
        candidate.deal().unwrap().terms,
        current.ledger.terms().unwrap()
    );
    assert_eq!(r.commit(t, b, candidate), Err(Error::Stale));
    assert_eq!(locked, r.snapshot(t, &lives()).unwrap());
    let stale = r.prepare(t, a, current, deliver).unwrap();
    assert_eq!(r.commit(clock(1), a, stale), Err(Error::Stale));
    assert!(r.advance(t).is_err());
    let accepted = r.prepare(clock(1), a, current, deliver).unwrap();
    let replay = r.prepare(clock(1), a, current, deliver).unwrap();
    r.commit(clock(1), a, accepted).unwrap();
    assert_eq!(r.commit(clock(1), a, replay), Err(Error::Stale));
    assert_eq!(score(&r, Faction::ValleyAid), 1);
    assert_eq!(r.pending(a).count(), 0);
}

#[test]
fn discarded_bag_candidate_and_stale_trade_cannot_rewrite_a_new_claim() {
    let (mut r, _, [id, ..]) = setup();
    let (a, b, t) = (who(A), who(B), clock(1));
    let view = r.panel(t, id, a).unwrap();
    let before = r.snapshot(t, &lives()).unwrap();
    let trade = Action::Trade(Offer::Basic);
    {
        let rejected = r.prepare(t, a, view, trade).unwrap();
        assert_eq!(rejected.source(), view);
        assert_eq!(rejected.standing_after(), view.actor);
        assert_eq!(
            rejected.deal().unwrap(),
            view.ledger
                .preview_trade(t.elapsed_ticks(), Offer::Basic, view.actor.reputation)
                .unwrap()
        );
        // A failed bag trial drops this prepared action.
    }
    assert_eq!(r.snapshot(t, &lives()).unwrap(), before);
    let stale = r.prepare(t, a, view, trade).unwrap();
    act(&mut r, t, id, b, Action::Accept(1));
    let locked = r.snapshot(t, &lives()).unwrap();
    assert_eq!(r.commit(t, a, stale), Err(Error::Stale));
    let current = r.panel(t, id, a).unwrap();
    let forged = Panel {
        revision: current.revision,
        ..view
    };
    assert!(matches!(r.prepare(t, a, forged, trade), Err(Error::Stale)));
    assert_eq!(r.snapshot(t, &lives()).unwrap(), locked);
    act(&mut r, t, id, a, trade);
    assert_eq!(r.pending(b).collect::<Vec<_>>(), vec![id]);
    act(&mut r, t, id, b, Action::Deliver(1));
    assert_eq!(
        r.standing(b).unwrap().reputation.score(Faction::ValleyAid),
        1
    );
    assert_eq!(score(&r, Faction::ValleyAid), 0);
}

#[test]
fn other_resident_reputation_invalidates_uncommitted_trade_and_reservations_survive() {
    let (mut r, _, [id, peer, _]) = setup();
    let (a, t) = (who(A), clock(0));
    let before = r.panel(t, id, a).unwrap();
    let old = r
        .prepare(t, a, before, Action::Trade(Offer::Basic))
        .unwrap();
    act(&mut r, t, peer, a, Action::Accept(1));
    act(&mut r, t, peer, a, Action::Deliver(1));
    assert_eq!(r.commit(t, a, old), Err(Error::Stale));
    let after = r.panel(t, id, a).unwrap();
    assert_eq!(after.ledger, before.ledger);
    assert_eq!(after.revision, before.revision);
    assert_ne!(after.actor, before.actor);
    for _ in 0..6 {
        act(&mut r, t, id, a, Action::Trade(Offer::Trusted));
    }
    let view = r.panel(t, id, a).unwrap();
    assert_eq!(view.revision, before.revision + 6);
    assert!(matches!(
        r.prepare(t, a, view, Action::Trade(Offer::Basic)),
        Err(Error::Relief(relief::Error::Reserved))
    ));
    act(&mut r, t, id, a, Action::Accept(1));
    act(&mut r, t, id, a, Action::Deliver(1));
    assert_eq!(score(&r, Faction::ValleyAid), 2);
    assert_eq!(
        r.panel(t, id, a)
            .unwrap()
            .ledger
            .fields()
            .stock
            .fields()
            .bandages,
        0
    );
}

#[test]
fn offline_deadlines_are_inclusive_for_default_and_independent_of_rejected_actions() {
    let (mut r, terrain, ids) = setup();
    let a = who(A);
    for id in ids.into_iter().rev() {
        act(&mut r, clock(0), id, a, Action::Accept(1));
    }
    assert_eq!(r.pending(a).collect::<Vec<_>>(), ids);
    let before = clock(DELIVERY_TICKS - 1);
    let due = clock(DELIVERY_TICKS);
    let view = r.panel(before, ids[0], a).unwrap();
    let delivery = r.prepare(before, a, view, Action::Deliver(1)).unwrap();
    let mut saved = r.snapshot(before, &lives()).unwrap();
    saved.residents.reverse();
    saved.scores.reverse();
    let mut reopened = Roster::restore(SEED, before, &lives(), &saved, &terrain, FREE).unwrap();
    assert_eq!(r.commit(due, a, delivery), Err(Error::Stale));
    reopened.advance(due).unwrap();
    assert_eq!(r.snapshot(due, &lives()), reopened.snapshot(due, &lives()));
    assert_eq!(score(&r, Faction::ValleyAid), -2);
    assert_eq!(score(&r, Faction::RoadCrew), -1);
    assert_eq!(r.pending(a).count(), 0);
    assert!(r.deadlines.is_empty());
    assert!(r.claims.is_empty());
    assert!(r.start_life(A, CharacterLife::default()).is_err());
    assert_eq!(score(&r, Faction::RoadCrew), -1);
    let old = r.snapshot(due, &lives()).unwrap();
    r.retire(due, a).unwrap();
    assert_eq!(score(&r, Faction::RoadCrew), -1);
    let mut profiles = lives();
    profiles.get_mut(&A).unwrap().died_at = Some(due);
    assert_eq!(old, r.snapshot(due, &profiles).unwrap());
}

#[test]
fn retiring_closes_remaining_claims_only_and_successor_starts_fresh() {
    let (mut r, grid, ids) = setup();
    let a = who(A);
    act(&mut r, clock(0), ids[0], a, Action::Accept(1));
    for id in &ids[1..] {
        act(&mut r, clock(1), *id, a, Action::Accept(1));
    }
    let due = clock(DELIVERY_TICKS);
    r.retire(due, a).unwrap();
    assert_eq!(score(&r, Faction::ValleyAid), -2);
    assert_eq!(score(&r, Faction::RoadCrew), -1);
    assert!(r.retire(due, a).is_err());
    assert!(r.panel(due, ids[1], a).is_err());
    assert_eq!(r.pending(a).count(), 0);
    let mut current = lives();
    assert!(r.snapshot(due, &current).is_err());
    current.get_mut(&A).unwrap().died_at = Some(due);
    let saved = r.snapshot(due, &current).unwrap();
    assert!(saved.residents.iter().all(
        |v| matches!(v.phase, Phase::Waiting { .. }) && v.stock.bandages + v.stock.scrap == 11
    ));
    let mut next = Roster::restore(SEED, due, &current, &saved, &grid, FREE).unwrap();
    assert!(next
        .start_life(
            A,
            CharacterLife {
                generation: 3,
                died_at: None
            }
        )
        .is_err());
    let successor = next
        .start_life(
            A,
            CharacterLife {
                generation: 2,
                died_at: None,
            },
        )
        .unwrap();
    assert_eq!(
        next.standing(successor).unwrap().reputation,
        Reputation::default()
    );
    assert!(next.standing(a).is_none());
    let view = next.panel(due, ids[1], successor).unwrap();
    assert!(next
        .prepare(due, successor, view, Action::Deliver(1))
        .is_err());
}

#[test]
fn lazy_offer_expiry_and_supply_survive_a_failed_trade() {
    let (mut r, _, [id, ..]) = setup();
    let old = r.panel(clock(0), id, who(A)).unwrap();
    assert!(r
        .prepare(clock(OFFER_TICKS), who(A), old, Action::Accept(1))
        .is_err());
    let waiting = r.panel(clock(OFFER_TICKS), id, who(A)).unwrap();
    assert!(waiting.ledger.request().is_none());
    let t = clock(SUPPLY_TICKS * 100);
    assert!(r
        .prepare(t, who(A), waiting, Action::Trade(Offer::Basic))
        .is_err());
    let fresh = r.panel(t, id, who(A)).unwrap();
    assert_eq!(
        fresh.ledger,
        old.ledger.advance(t.elapsed_ticks(), None).unwrap().after
    );
    assert!(fresh.revision > waiting.revision);
    assert_eq!(fresh.ledger.fields().serial, 101);
    assert_eq!(fresh.ledger.fields().stock.fields().bandages, 12);
    assert_eq!(r.snapshot(t, &lives()).unwrap().residents[1].tick, 0);
}

#[test]
fn creation_validates_current_lives_and_never_backfills_residents() {
    let now = clock(10);
    let mut current = lives();
    current.insert(
        A,
        CharacterLife {
            generation: 42,
            died_at: Some(now),
        },
    );
    let mut r = Roster::from_current_lives(SEED, now, &current).unwrap();
    assert!(r.is_empty());
    let saved = r.snapshot(now, &current).unwrap();
    assert_eq!(saved.scores.len(), 2);
    assert!(saved
        .scores
        .iter()
        .all(|v| v.valley_aid == 0 && v.road_crew == 0));
    assert_eq!(saved.scores[0].generation, 42);
    assert!(r.snapshot(clock(11), &current).is_err());
    assert!(Roster::from_current_lives(SEED, clock(9), &current).is_err());
    assert!(r.start_life([0; 16], CharacterLife::default()).is_err());
    assert!(r.start_life(B, CharacterLife::default()).is_err());
    current.get_mut(&A).unwrap().generation = 0;
    assert!(Roster::from_current_lives(SEED, now, &current).is_err());
    assert!(Roster::from_current_lives(
        SEED,
        now,
        &BTreeMap::from([([0; 16], CharacterLife::default())])
    )
    .is_err());
    let too_many = (1..=MAX_PROFILES as u128 + 1)
        .map(|i| (i.to_be_bytes(), CharacterLife::default()))
        .collect();
    assert!(matches!(
        Roster::from_current_lives(SEED, now, &too_many),
        Err(Error::Capacity)
    ));
}

#[test]
fn restore_rejects_missing_terrain_cross_entity_conflicts_and_partial_rosters() {
    let (r, terrain, _) = setup();
    let now = clock(0);
    let saved = r.snapshot(now, &lives()).unwrap();
    let key = saved.residents[2].patrol.identity;
    let area = actor_bounds(saved.residents[2].patrol.position);
    let id_taken = |n, _| n == key.network_id;
    let uuid_taken = |_, u| u == key.uuid;
    let blocked = |b: CollisionBox| area.overlaps(&b);
    for ext in [
        External {
            other_entities: MAX_ENTITIES - 2,
            ..FREE
        },
        External {
            other_entities: usize::MAX,
            ..FREE
        },
        External {
            taken: &id_taken,
            ..FREE
        },
        External {
            taken: &uuid_taken,
            ..FREE
        },
        External {
            occupied: &blocked,
            ..FREE
        },
    ] {
        assert!(Roster::restore(SEED, now, &lives(), &saved, &terrain, ext).is_err());
    }
    let mut missing = terrain.clone();
    missing.unload_column(key.home);
    assert!(Roster::restore(SEED, now, &lives(), &saved, &missing, FREE).is_err());
    assert!(Roster::restore(SEED + 1, now, &lives(), &saved, &terrain, FREE).is_err());
    let mut conflict = saved.clone();
    conflict.residents[2].patrol = saved.residents[0].patrol;
    conflict.residents[2].patrol.identity =
        Identity::for_home(SEED, HOMES[0], Faction::RoadCrew).unwrap();
    assert!(matches!(
        Roster::restore(SEED, now, &lives(), &conflict, &terrain, FREE),
        Err(Error::Conflict)
    ));
    let mut with_player = lives();
    with_player.insert(key.uuid, CharacterLife::default());
    let mut duplicate = saved.clone();
    duplicate.scores.push(ScoreRecord {
        uuid: key.uuid,
        generation: 1,
        valley_aid: 0,
        road_crew: 0,
    });
    assert!(matches!(
        Roster::restore(SEED, now, &with_player, &duplicate, &terrain, FREE),
        Err(Error::Conflict)
    ));
    assert_eq!(r.snapshot(now, &lives()).unwrap(), saved);
}

#[test]
fn restore_validates_raw_facts_and_current_living_owner() {
    let (mut r, terrain, [id, ..]) = setup();
    let now = clock(3);
    act(&mut r, now, id, who(A), Action::Accept(1));
    let saved = r.snapshot(now, &lives()).unwrap();
    let load = |s: &Snapshot| Roster::restore(SEED, now, &lives(), s, &terrain, FREE);
    let corrupt = |edit: fn(&mut Snapshot)| {
        let mut s = saved.clone();
        edit(&mut s);
        assert!(load(&s).is_err(), "accepted {s:?}");
    };
    corrupt(|s| s.as_of += 1);
    corrupt(|s| s.residents.push(s.residents[0]));
    corrupt(|s| s.residents[0].patrol.identity.network_id ^= 1);
    corrupt(|s| s.residents[0].patrol.identity.uuid[0] ^= 1);
    corrupt(|s| s.residents[0].patrol.position[0] = f32::NAN);
    corrupt(|s| s.residents[0].patrol.end = s.residents[0].patrol.start);
    corrupt(|s| s.residents[0].revision = 0);
    corrupt(|s| s.residents[0].revision = 1);
    corrupt(|s| s.residents[0].revision = u64::MAX - 1);
    corrupt(|s| s.residents[0].revision = u64::MAX);
    corrupt(|s| s.residents[0].faction_id = 99);
    corrupt(|s| {
        s.residents[0].faction_id = Faction::RoadCrew as u8;
        s.residents[0].stock = Stock::new(Faction::RoadCrew).fields();
    });
    corrupt(|s| s.residents[0].stock.bandages = u32::MAX);
    corrupt(|s| s.residents[0].stock.bandages = 0);
    corrupt(|s| s.residents[0].stock.scrap = 1);
    corrupt(|s| s.residents[0].created_at = 4);
    corrupt(|s| s.residents[0].tick = 4);
    corrupt(|s| s.residents[0].serial = 0);
    corrupt(|s| s.scores.clear());
    corrupt(|s| s.scores.push(s.scores[0]));
    corrupt(|s| s.scores[0] = s.scores[1]);
    corrupt(|s| s.scores[0].generation = 0);
    corrupt(|s| s.scores[0].generation = 2);
    corrupt(|s| s.scores[0].uuid = [0; 16]);
    corrupt(|s| s.scores[0].valley_aid = -3);
    corrupt(|s| s.scores[1].road_crew = 3);
    for owner in [who([9; 16]), Character::new(A, 2).unwrap()] {
        let mut s = saved.clone();
        let Phase::Active(request) = &mut s.residents[0].phase else {
            panic!()
        };
        request.claim.as_mut().unwrap().owner = owner;
        assert!(load(&s).is_err());
    }
    let mut dead = lives();
    dead.get_mut(&A).unwrap().died_at = Some(now);
    assert!(Roster::restore(SEED, now, &dead, &saved, &terrain, FREE).is_err());
    let restored = load(&saved).unwrap();
    assert_eq!(restored.snapshot(now, &lives()).unwrap(), saved);
    assert_eq!(restored.pending(who(A)).collect::<Vec<_>>(), vec![id]);
}

#[test]
fn restore_catches_up_older_claims_in_stable_order() {
    let (mut r, terrain, ids) = setup();
    for id in ids {
        act(&mut r, clock(0), id, who(A), Action::Accept(1));
    }
    let mut saved = r.snapshot(clock(0), &lives()).unwrap();
    let now = clock(DELIVERY_TICKS + SUPPLY_TICKS);
    saved.as_of = now.elapsed_ticks();
    saved.residents.reverse();
    let resumed = Roster::restore(SEED, now, &lives(), &saved, &terrain, FREE).unwrap();
    r.advance(now).unwrap();
    assert_eq!(r.snapshot(now, &lives()), resumed.snapshot(now, &lives()));
    assert_eq!(score(&resumed, Faction::ValleyAid), -2);
    assert_eq!(resumed.pending(who(A)).count(), 0);
}

// Isolate the roster's creation invariant: each mutation must first pass
// A2 and A3's generic validation, including the correct live claimant.
fn reject_forged_initial(
    saved: &Snapshot,
    grid: &Grid,
    index: usize,
    edit: impl FnOnce(&mut ResidentRecord),
) {
    let mut bad = saved.clone();
    let record = &mut bad.residents[index];
    edit(record);
    let stock = Stock::from_fields(record.faction_id, record.stock).unwrap();
    let Phase::Active(request) = record.phase else {
        panic!()
    };
    let fields = relief::Fields {
        stock,
        created_at: record.created_at,
        tick: record.tick,
        serial: record.serial,
        phase: record.phase,
    };
    Relief::restore(fields, saved.as_of, request.claim.map(|c| c.owner)).unwrap();
    let error = if record.revision == 1 {
        Error::InvalidRevision
    } else {
        Error::Relief(relief::Error::InvalidState)
    };
    assert_eq!(
        Roster::restore(SEED, clock(saved.as_of), &lives(), &bad, grid, FREE).err(),
        Some(error)
    );
}

#[test]
fn revision_one_rejects_extra_specialty_and_unearned_trade_inputs_for_both_factions() {
    let (r, grid, _) = setup();
    let saved = r.snapshot(clock(0), &lives()).unwrap();
    for index in [0, 2] {
        assert_eq!(saved.residents[index].revision, 1);
        reject_forged_initial(&saved, &grid, index, |v| match v.patrol.identity.faction {
            Faction::ValleyAid => v.stock.bandages += 1,
            Faction::RoadCrew => v.stock.scrap += 1,
        });
        reject_forged_initial(&saved, &grid, index, |v| v.stock.planks += 1);
        reject_forged_initial(&saved, &grid, index, |v| v.stock.berries += 1);
    }
}

#[test]
fn first_notice_is_fixed_before_and_after_trade_and_acceptance() {
    let created = clock(37);
    let now = clock(42);
    let (mut r, grid, ids) = setup_at(created);
    for index in [0, 2] {
        let id = ids[index];
        let view = r.panel(now, id, who(A)).unwrap();
        assert_eq!(view.revision, 1);
        for action in [
            None,
            Some(Action::Trade(Offer::Basic)),
            Some(Action::Accept(1)),
        ] {
            if let Some(action) = action {
                act(&mut r, now, id, who(A), action);
            }
            let saved = r.snapshot(now, &lives()).unwrap();
            let reopened = Roster::restore(SEED, now, &lives(), &saved, &grid, FREE).unwrap();
            assert_eq!(reopened.snapshot(now, &lives()).unwrap(), saved);
            reject_forged_initial(&saved, &grid, index, |v| {
                let Phase::Active(request) = &mut v.phase else {
                    panic!()
                };
                request.opened_at += 1;
            });
            reject_forged_initial(&saved, &grid, index, |v| {
                let Phase::Active(request) = &mut v.phase else {
                    panic!()
                };
                request.quantity = std::num::NonZeroU32::MIN;
                // Keep the reduced shortage consistent with A3's generic ledger.
                match v.patrol.identity.faction {
                    Faction::ValleyAid => v.stock.drinks = 1,
                    Faction::RoadCrew => v.stock.rations = 1,
                }
            });
        }
    }
}

#[test]
fn moving_the_first_opening_cannot_extend_the_claim_window_by_one_tick() {
    let (mut r, grid, ids) = setup();
    let last_valid = clock(OFFER_TICKS - 1);
    for id in [ids[0], ids[2]] {
        act(&mut r, last_valid, id, who(A), Action::Accept(1));
    }
    let end = clock(OFFER_TICKS);
    r.advance(end).unwrap();
    let saved = r.snapshot(end, &lives()).unwrap();
    let valid = Roster::restore(SEED, end, &lives(), &saved, &grid, FREE).unwrap();
    assert_eq!(valid.snapshot(end, &lives()).unwrap(), saved);
    for index in [0, 2] {
        reject_forged_initial(&saved, &grid, index, |v| {
            let Phase::Active(request) = &mut v.phase else {
                panic!()
            };
            request.opened_at += 1;
            request.claim.as_mut().unwrap().accepted_at += 1;
            v.tick += 1;
        });
    }
}

// Verify generic restoration first so the rejection is specific to residents.
fn reject_late_close(saved: &Snapshot, index: usize, now: WorldClock, grid: &Grid) {
    let r = saved.residents[index];
    let fields = relief::Fields {
        stock: Stock::from_fields(r.faction_id, r.stock).unwrap(),
        created_at: r.created_at,
        tick: r.tick,
        serial: r.serial,
        phase: r.phase,
    };
    Relief::restore(fields, saved.as_of, None).unwrap();
    assert_eq!(
        Roster::restore(SEED, now, &lives(), saved, grid, FREE).err(),
        Some(Error::Relief(relief::Error::InvalidState))
    );
}

#[test]
fn first_cooldown_rejects_late_initial_stock_records() {
    let (mut roster, grid, _) = setup();
    let tick = OFFER_TICKS + DELIVERY_TICKS;
    let now = clock(tick);
    roster.advance(now).unwrap();
    let saved = roster.snapshot(now, &lives()).unwrap();
    for index in [0, 2] {
        for revision in [1, 2, 3] {
            let mut bad = saved.clone();
            let r = &mut bad.residents[index];
            assert_eq!((r.created_at, r.serial), (0, 1));
            assert_eq!(r.stock, Stock::new(r.patrol.identity.faction).fields());
            r.tick = tick;
            r.revision = revision;
            r.phase = Phase::Waiting {
                ready_at: tick + relief::COOLDOWN_TICKS,
            };
            if revision == 1 {
                assert_eq!(
                    Roster::restore(SEED, now, &lives(), &bad, &grid, FREE).err(),
                    Some(Error::InvalidRevision)
                );
            } else {
                reject_late_close(&bad, index, now, &grid);
            }
        }
    }
}

#[test]
fn first_cooldown_bounds_the_actual_timeout_not_the_snapshot_clock() {
    let created = 37;
    let (mut roster, grid, ids) = setup_at(clock(created));
    let last = created + OFFER_TICKS - 1;
    let due = last + DELIVERY_TICKS;
    let ready_at = due + relief::COOLDOWN_TICKS;
    for id in [ids[0], ids[2]] {
        act(&mut roster, clock(last), id, who(A), Action::Accept(1));
    }
    // Cross the deadline in one step. The stored tick is already outside
    // the close window, but A3 settled exactly at the deadline.
    let now = clock(due + 1);
    roster.advance(now).unwrap();
    let saved = roster.snapshot(now, &lives()).unwrap();
    let restore = |time, snapshot: &Snapshot| {
        Roster::restore(SEED, time, &lives(), snapshot, &grid, FREE).unwrap()
    };
    assert_eq!(restore(now, &saved).snapshot(now, &lives()).unwrap(), saved);
    for index in [0, 2] {
        let r = saved.residents[index];
        assert_eq!((r.tick, r.serial, r.revision), (due + 1, 1, 3));
        assert_eq!(r.phase, Phase::Waiting { ready_at });
        let mut bad = saved.clone();
        bad.residents[index].phase = Phase::Waiting {
            ready_at: ready_at + 1,
        };
        reject_late_close(&bad, index, now, &grid);
    }

    let later = clock(ready_at + 1);
    roster.advance(later).unwrap();
    let lazy = roster.snapshot(later, &lives()).unwrap();
    assert_eq!(lazy.residents, saved.residents);
    let mut reopened = restore(later, &lazy);
    assert_eq!(reopened.snapshot(later, &lives()).unwrap(), lazy);
    for id in [ids[0], ids[2]] {
        act(&mut reopened, later, id, who(A), Action::Accept(2));
    }
    let second_due = ready_at + 1 + DELIVERY_TICKS;
    let end = clock(second_due);
    reopened.advance(end).unwrap();
    let second = reopened.snapshot(end, &lives()).unwrap();
    for index in [0, 2] {
        let r = second.residents[index];
        assert_eq!(r.serial, 2);
        assert_eq!(
            r.phase,
            Phase::Waiting {
                ready_at: second_due + relief::COOLDOWN_TICKS
            }
        );
    }
    assert_eq!(
        restore(end, &second).snapshot(end, &lives()).unwrap(),
        second
    );
}

#[test]
fn first_cooldown_allows_immediate_delivery_and_elapsed_ready_time() {
    let created = 37;
    let start = clock(created);
    let (mut roster, grid, ids) = setup_at(start);
    let now = clock(created + relief::COOLDOWN_TICKS + 1);
    for id in [ids[0], ids[2]] {
        act(&mut roster, start, id, who(A), Action::Accept(1));
        act(&mut roster, start, id, who(A), Action::Deliver(1));
    }
    for id in [ids[0], ids[2]] {
        let ledger = roster.panel(now, id, who(A)).unwrap().ledger;
        assert_eq!(
            ledger.fields().phase,
            Phase::Waiting {
                ready_at: created + relief::COOLDOWN_TICKS
            }
        );
    }
    let saved = roster.snapshot(now, &lives()).unwrap();
    let load = |s: &Snapshot| Roster::restore(SEED, now, &lives(), s, &grid, FREE);
    assert_eq!(
        load(&saved).unwrap().snapshot(now, &lives()).unwrap(),
        saved
    );
    for ready_at in [0, created + relief::COOLDOWN_TICKS - 1, u64::MAX] {
        let mut bad = saved.clone();
        bad.residents[0].phase = Phase::Waiting { ready_at };
        assert_eq!(
            load(&bad).err(),
            Some(Error::Relief(relief::Error::InvalidState))
        );
    }
}

#[test]
fn untouched_and_tick_only_ledgers_reopen_lazily_past_the_first_deadline() {
    let created = clock(37);
    let (mut r, grid, ids) = setup_at(created);
    let fresh = r.snapshot(created, &lives()).unwrap();
    let restored = Roster::restore(SEED, created, &lives(), &fresh, &grid, FREE).unwrap();
    assert_eq!(restored.snapshot(created, &lives()).unwrap(), fresh);
    for id in [ids[0], ids[2]] {
        let view = r.panel(clock(42), id, who(A)).unwrap();
        assert_eq!(view.revision, 1);
        assert_eq!(view.ledger.fields().tick, 42);
    }
    let later = clock(37 + SUPPLY_TICKS);
    r.advance(later).unwrap();
    let lazy = r.snapshot(later, &lives()).unwrap();
    assert_eq!(lazy.residents[1].tick, 37);
    assert!(lazy
        .residents
        .iter()
        .all(|v| v.revision == 1 && v.tick < lazy.as_of));
    let mut reopened = Roster::restore(SEED, later, &lives(), &lazy, &grid, FREE).unwrap();
    assert_eq!(reopened.snapshot(later, &lives()).unwrap(), lazy);
    for id in ids {
        let view = reopened.panel(later, id, who(A)).unwrap();
        assert_eq!(view, r.panel(later, id, who(A)).unwrap());
        assert!(view.ledger.fields().serial > 1);
    }
    let next = reopened.snapshot(later, &lives()).unwrap();
    let resumed = Roster::restore(SEED, later, &lives(), &next, &grid, FREE).unwrap();
    assert_eq!(resumed.snapshot(later, &lives()).unwrap(), next);
}
