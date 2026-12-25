use super::*;
use crate::voxel::survivors::patrol::{Behavior, Local};

#[test]
fn greeting_uses_only_the_simulation_step_and_the_pose_must_be_current() {
    let (mut r, terrain, [id, other]) = setup(&lives());
    let time = clock(CREATED);
    let [x, y, z] = r.patrol(id).unwrap().facts().end;
    let visitor = [x as f32 + 0.5, y as f32, z as f32 + 0.5];
    let mut local = Local {
        grid: &terrain,
        players: &[(7, visitor)],
        others: &[],
        vehicles: &[],
    };
    let tick = 50_000;
    assert_eq!(r.step(id, tick, &local), Ok(Behavior::Greeting(7)));
    let greeted = public(&r, id, tick);
    assert!(greeted.greeting);
    let notice = r.notice(time, &greeted, tick).unwrap();
    assert_eq!(notice.tick, CREATED);
    for wrong in [CREATED, tick - 1, tick + 1] {
        assert_eq!(r.notice(time, &greeted, wrong), Err(Error::Stale));
    }
    let asleep = public(&r, id, tick + 1);
    assert!(!asleep.greeting);
    assert_eq!(r.notice(time, &asleep, tick + 1), Ok(notice));
    assert_eq!(r.notice(time, &asleep, tick), Err(Error::Stale));
    assert_eq!(r.notice(time, &asleep, tick - 1), Err(Error::Stale));
    for stale in [
        PublicResident {
            id: other,
            ..asleep
        },
        PublicResident {
            faction: Faction::RoadCrew as u8,
            ..asleep
        },
        PublicResident {
            yaw: if asleep.yaw == 0.0 { 1.0 } else { 0.0 },
            ..asleep
        },
        PublicResident {
            yaw: f32::NAN,
            ..asleep
        },
    ] {
        assert_eq!(r.notice(time, &stale, tick + 1), Err(Error::Stale));
    }
    local.players = &[];
    let moved = tick + 2 + u64::from(r.patrol(id).unwrap().facts().wait_ticks);
    for step in tick + 2..=moved {
        r.step(id, step, &local).unwrap();
    }
    let current = public(&r, id, moved);
    assert_ne!(current.position, asleep.position);
    assert_eq!(r.notice(time, &asleep, moved), Err(Error::Stale));
    assert_eq!(r.notice(time, &current, moved), Ok(notice));
}

#[test]
fn missing_and_misdirected_resident_indices_fail_locally_without_panicking() {
    let (mut r, _, [id, other]) = setup(&lives());
    let row = public(&r, id, 100);
    let neighbor = public(&r, other, 100);
    let query = |r: &Roster| r.notice(clock(CREATED), &row, 100);
    let uuid = r.patrol(id).unwrap().facts().identity.uuid;
    r.uuids.remove(&uuid);
    assert_eq!(query(&r), Err(Error::InvalidPatrol));
    r.uuids.insert(uuid);
    r.seed += 1; // Both indices still match but the patrol is no longer canonical.
    assert_eq!(query(&r), Err(Error::InvalidPatrol));
    r.seed = SEED;
    let handle = r.ids.remove(&id).unwrap();
    assert_eq!(query(&r), Err(Error::Stale));
    r.ids.insert(id, r.ids[&other]);
    assert_eq!(query(&r), Err(Error::InvalidPatrol));
    r.ids.insert(id, handle);
    assert!(query(&r).is_ok());
    r.world.despawn(handle).unwrap();
    assert_eq!(query(&r), Err(Error::Stale));
    // No traversal of the unrelated broken entry.
    assert!(r.notice(clock(CREATED), &neighbor, 100).is_ok());
    let wrong_component = r.world.spawn((0u32,));
    r.ids.insert(id, wrong_component);
    assert_eq!(query(&r), Err(Error::Stale));
}

#[test]
fn stored_revision_stock_and_clock_are_checked_before_catch_up() {
    let (mut r, _, [id, other]) = setup(&lives());
    let row = public(&r, id, 100);
    let query = |r: &Roster| r.notice(clock(r.now), &row, 100);
    r.write(id).revision = 0;
    assert_eq!(query(&r), Err(Error::InvalidRevision));
    r.write(id).revision = 1;
    let original = r.read(id).unwrap().ledger;
    r.write(id).ledger = r.read(other).unwrap().ledger;
    assert_eq!(query(&r), Err(Error::InvalidStock));
    r.write(id).ledger = original.advance(CREATED + 1, None).unwrap().after;
    assert_eq!(
        query(&r),
        Err(Error::Relief(exa_model::relief::Error::InvalidTime))
    );
    r.write(id).ledger = original;
    r.advance(clock(i64::MAX as u64)).unwrap();
    assert_eq!(query(&r), Err(Error::Stale)); // Next supply exceeds the wire range.
    r.advance(clock(i64::MAX as u64 + 1)).unwrap();
    assert_eq!(query(&r), Err(Error::InvalidClock));
}

#[test]
fn exact_living_generation_and_both_claim_indices_are_required() {
    let (mut r, _, [id, other]) = setup(&lives());
    let owner = who(A);
    let due = CREATED + DELIVERY_TICKS;
    act(&mut r, id, owner, Action::Accept(1));
    let row = public(&r, id, 100);
    let query = |r: &Roster| r.notice(clock(CREATED), &row, 100);
    let good = query(&r).unwrap();
    let profile = r.profiles.remove(&A).unwrap();
    assert_eq!(query(&r), Err(Error::InvalidLife));
    r.profiles.insert(A, profile);
    r.profiles.get_mut(&A).unwrap().dead = true;
    assert_eq!(query(&r), Err(Error::InvalidLife));
    r.profiles.insert(A, profile);
    r.profiles.get_mut(&A).unwrap().standing.owner = Character::new(A, 2).unwrap();
    assert_eq!(query(&r), Err(Error::InvalidLife));
    r.profiles.insert(A, profile);
    let claims = r.claims.remove(&owner).unwrap();
    r.claims.insert(who(B), claims.clone());
    assert_eq!(query(&r), Err(Error::Stale));
    r.claims.remove(&who(B));
    r.claims.entry(owner).or_default().insert(other);
    assert_eq!(query(&r), Err(Error::Stale));
    r.claims.insert(owner, claims);
    r.deadlines.remove(&(due, id));
    r.deadlines.insert((due, other));
    r.deadlines.insert((due + 1, id));
    assert_eq!(query(&r), Err(Error::Stale));
    r.deadlines.clear();
    r.deadlines.insert((due, id));
    assert_eq!(query(&r), Ok(good));
}
