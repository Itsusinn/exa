use super::*;
use crate::frontier::Error as SceneError;

fn dead() -> Snapshot3d {
    let mut w = world(ALICE);
    let owner = w.survival.as_mut().unwrap();
    owner.life.died_at = Some(clock(NOW));
    owner.death_cause = Some(DeathCause::Unknown);
    w.hp = 0;
    w.actors.remove(0);
    w
}

#[test]
fn frame_coverage_uses_retired_body_and_requires_the_notice_merge() {
    let mut w = dead();
    let edge = crate::WORLD_LIMIT as f32;
    w.body.position = [-edge + 0.5, -2., edge - 0.5];
    let items = catalog();
    let mut f = empty();
    let view = f.validate_view(Survival, ALICE, &w, &items).unwrap();
    assert_eq!(view.column_count(), 16);
    assert!(view.contains(crate::column_at(w.body.position)));
    assert!(!view.contains(crate::column_at(w.actors[0].position)));

    f.notices = frame(ALICE).notices;
    let error = Error::Notices(notices::Error::ResidentMismatch);
    assert_eq!(f.validate_view(Survival, ALICE, &w, &items), Err(error));
    assert_eq!(f.validate_for(Survival, ALICE, &w, &items), Err(error));
}

#[test]
fn registered_life_and_mode_are_independent_of_the_private_envelope() {
    let items = catalog();
    let mut w = world(ALICE);
    let mut f = frame(ALICE);
    for id in [0, 1 << 31, u32::MAX] {
        assert_eq!(
            f.validate_for(Survival, id, &w, &items),
            Err(Error::PlayerId)
        );
    }
    assert_eq!(f.validate_for(Sandbox, ALICE, &w, &items), Err(Error::Mode));
    let check = |f: &FrontierSnapshot, w: &Snapshot3d| f.validate_for(Survival, ALICE, w, &items);
    w.seq = u32::MAX;
    f.tick = 0;
    check(&f, &w).unwrap();
    w.survival.as_mut().unwrap().life.generation += 1;
    assert_eq!(
        check(&f, &w),
        Err(Error::Private(private::Error::Recipient))
    );
    w.survival.as_mut().unwrap().life.generation = 0;
    assert_eq!(check(&f, &w), Err(Error::Generation));
    w.survival.as_mut().unwrap().life.generation = LIFE;
    f.private.as_mut().unwrap().elapsed_ticks = f.tick;
    assert_eq!(check(&f, &w), Err(Error::Private(private::Error::Clock)));
    f.private = None;
    assert_eq!(check(&f, &w), Err(Error::MissingPrivate));
    w.survival = None;
    assert_eq!(check(&f, &w), Err(Error::Mode));
}

#[test]
fn health_and_migrated_cause_must_agree_with_death_at_this_calendar() {
    let items = catalog();
    let check = |w: &Snapshot3d| empty().validate_for(Survival, ALICE, w, &items);
    let mut w = dead();
    check(&w).unwrap();
    w.survival.as_mut().unwrap().death_cause = Some(DeathCause::Combat);
    check(&w).unwrap();
    w.survival.as_mut().unwrap().life.died_at = Some(clock(NOW + 1));
    assert_eq!(check(&w), Err(Error::DeathTime));
    w.survival.as_mut().unwrap().life.died_at = Some(clock(0));
    w.survival.as_mut().unwrap().death_cause = None;
    assert_eq!(check(&w), Err(Error::DeathCause));
    for hp in [-1, 1, 101] {
        w.hp = hp;
        assert_eq!(check(&w), Err(Error::Health));
    }
    let mut live = world(ALICE);
    live.survival.as_mut().unwrap().death_cause = Some(DeathCause::Unknown);
    assert_eq!(check(&live), Err(Error::DeathCause));
    live.hp = 0;
    assert_eq!(check(&live), Err(Error::Health));
}

#[test]
fn dead_viewer_sees_another_driver_but_has_neither_actor_nor_stream() {
    let items = catalog();
    let mut w = dead();
    let mut f = frame(ALICE);
    f.scene = PublicScene::new(vec![car(Some(BOB))], vec![resident()]).unwrap();
    w.actors[0].position = [5., 26.3, 1.];
    let check = |f: &FrontierSnapshot, w: &Snapshot3d| f.validate_for(Survival, ALICE, w, &items);
    assert_eq!(check(&f, &w), Err(Error::UnexpectedPrivate));
    f.private = None;
    check(&f, &w).unwrap();
    w.actors.push(actor(ALICE));
    assert_eq!(check(&f, &w), Err(Error::UnexpectedActor));
    w.actors.pop();
    w.actors[0].hp = 0;
    assert_eq!(
        check(&f, &w),
        Err(Error::Scene(SceneError::InvalidDriverActor))
    );
    w.actors.clear();
    assert_eq!(
        check(&f, &w),
        Err(Error::Scene(SceneError::MissingDriverActor))
    );
}

#[test]
fn sandbox_keeps_zero_hp_and_unoccupied_cars_only() {
    let items = catalog();
    let mut w = world(ALICE);
    w.survival = None;
    w.hp = 0;
    w.actors[0].hp = 0;
    let check = |f: &FrontierSnapshot| f.validate_for(Sandbox, ALICE, &w, &items);
    let mut f = empty();
    check(&f).unwrap();
    f.scene = PublicScene::new(vec![car(None)], vec![]).unwrap();
    check(&f).unwrap();
    f.private = frame(BOB).private;
    assert_eq!(check(&f), Err(Error::UnexpectedPrivate));
    f.private = None;
    f.scene = PublicScene::new(vec![car(Some(BOB))], vec![]).unwrap();
    assert_eq!(check(&f), Err(Error::SandboxDriver));
    let mut populated = frame(ALICE);
    populated.private = None;
    assert_eq!(check(&populated), Err(Error::SandboxResidents));
    populated.scene = PublicScene::default();
    assert_eq!(check(&populated), Err(Error::SandboxResidents));
    w.actors.remove(0);
    assert_eq!(
        empty().validate_for(Sandbox, ALICE, &w, &items),
        Err(Error::MissingActor)
    );
}

#[test]
fn owner_requires_exactly_one_matching_player() {
    let items = catalog();
    let f = frame(ALICE);
    let check = |w: &Snapshot3d| f.validate_for(Survival, ALICE, w, &items);
    let mut w = world(ALICE);
    let me = actor(ALICE);
    for wrong in [
        Actor3d {
            kind: 1,
            ..me.clone()
        },
        Actor3d {
            hp: 0,
            ..me.clone()
        },
        Actor3d {
            max_hp: 99,
            ..me.clone()
        },
        Actor3d {
            position: actor(BOB).position,
            ..me.clone()
        },
    ] {
        w.actors[0] = wrong;
        assert_eq!(check(&w), Err(Error::ActorMismatch));
    }
    w.actors[0] = me.clone();
    w.actors.push(me);
    assert_eq!(check(&w), Err(Error::DuplicateActor));
    w.actors.clear();
    assert_eq!(check(&w), Err(Error::MissingActor));
}

#[test]
fn legacy_zombie_prefix_is_valid_until_an_exact_resident_collision() {
    let items = catalog();
    let mut w = world(ALICE);
    let f = frame(ALICE);
    w.actors.push(Actor3d {
        kind: 1,
        hp: 30,
        max_hp: 30,
        ..actor(resident().id + 1)
    });
    f.validate_for(Survival, ALICE, &w, &items).unwrap();
    w.actors.last_mut().unwrap().id = resident().id;
    assert_eq!(
        f.validate_for(Survival, ALICE, &w, &items),
        Err(Error::Scene(SceneError::ResidentAsActor))
    );
}
