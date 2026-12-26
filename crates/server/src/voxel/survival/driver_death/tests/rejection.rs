use super::*;

#[test]
fn invalid_driver_or_occupied_pose_keeps_live_bindings_items_and_input_for_retry() {
    let mut w = world();
    let _a = login(&mut w, 1, A);
    let _b = login(&mut w, 2, B);
    let id = car(&mut w, PARK, 0.);
    change(
        &mut w,
        id,
        Change::Deposit {
            slot: 8,
            item: knife(),
        },
    );
    let other = car(&mut w, [33.5, 7., 36.5], 0.);
    board(&mut w, id, 1);
    board(&mut w, other, 2);
    w.input(1, 1, gas()).unwrap();
    let before = w.frontier_snapshot().unwrap();
    let peer = w.players[&2].character.body.position;
    let original = w.players[&1].character.life;
    w.end_life(1);
    assert_eq!(w.players[&1].life_phase(), LifePhase::Alive);
    lethal(&mut w);
    let p = &w.players[&1];
    let (body, needs, inventory) = (
        p.character.body,
        p.character.needs,
        p.character.inventory.clone(),
    );
    for fault in 0..15 {
        let p = w.players.get_mut(&1).unwrap();
        match fault {
            0 => p.profile.uuid = None,
            1 => p.profile.uuid = Some(B),
            2 => p.character.life.generation += 1,
            3 => p.character.body.position = peer,
            4 => p.character.body.velocity[0] = f32::NAN,
            5 => p.character.inventory.selected = u8::MAX,
            6 => p.character.inventory.slots[4] = Some(knife()),
            7 => p.character.needs = needs::Needs::new(2),
            8 => p.character.death_cause = None,
            9 => p.character.death_cause = Some(DeathCause::Dehydration),
            10 => p.character.death_cause = Some(DeathCause::Unknown),
            11 => w.terrain.set([40, 6, 30], AIR),
            12 => w.terrain.set([40, 9, 30], STONE),
            13 => p.profile.uuid = Some([9; 16]), // No matching roster entry.
            _ => {
                w.spawn_test_npc(91, PARK);
            }
        }
        let bag = w.players[&1].character.inventory.clone();
        w.end_life(1);
        assert_eq!(
            w.players[&1].life_phase(),
            LifePhase::Fatal,
            "fault {fault}"
        );
        assert_eq!(w.players[&1].character.inventory, bag);
        assert_eq!(w.players[&1].connection.inputs.inbox, [(1, gas())]);
        assert_eq!(w.frontier.fleet.driven_by(1).unwrap().id, id);
        assert_eq!(w.frontier.fleet.get(id).unwrap().driver, Some(1));
        assert_eq!(w.frontier.fleet.driven_by(2).unwrap().id, other);
        assert!(w.survival.columns.is_empty());
        assert_eq!(w.survival.last_id, 0);
        assert!(!w.take_survival_dirty());
        let p = w.players.get_mut(&1).unwrap();
        p.profile.uuid = Some(A);
        p.character.death_cause = Some(DeathCause::Combat);
        p.character.body = body;
        p.character.needs = needs;
        p.character.life = original;
        p.character.inventory.clone_from(&inventory);
        w.npcs.clear();
        w.terrain.set([40, 6, 30], GRASS);
        w.terrain.set([40, 9, 30], AIR);
        assert_eq!(w.frontier_snapshot().unwrap(), before);
    }
    w.end_life(1);
    assert!(w.awaiting_successor(1));
    assert_eq!(w.survival.last_id, 1);
}

#[test]
fn retirement_clock_rejection_does_not_publish_prepared_leave() {
    let mut w = world();
    let _a = login(&mut w, 1, A);
    let id = car(&mut w, PARK, 0.);
    board(&mut w, id, 1);
    let old_clock = w.clock;
    advance(&mut w, 1, 1);
    let current = w.clock;
    let before = w.frontier_snapshot().unwrap();
    let state = w.frontier.fleet.get(id).unwrap().state;
    let inventory = w.players[&1].character.inventory.clone();
    lethal(&mut w);
    // Valid owner and geometry. Only Roster::retire rejects this older clock.
    w.clock = old_clock;
    w.end_life(1);
    assert_eq!(w.players[&1].life_phase(), LifePhase::Fatal);
    assert_eq!(w.players[&1].character.inventory, inventory);
    assert_eq!(w.frontier.fleet.driven_by(1).unwrap().state, state);
    assert_eq!(w.frontier.fleet.get(id).unwrap().driver, Some(1));
    assert_eq!(w.survival.last_id, 0);
    assert!(!w.take_survival_dirty());
    w.clock = current;
    assert_eq!(w.frontier_snapshot().unwrap(), before);
    w.end_life(1);
    assert!(w.awaiting_successor(1));
    assert_eq!(w.frontier.fleet.get(id).unwrap().driver, None);
}

#[test]
fn last_persistable_bag_id_is_inclusive_and_exhaustion_rejects_both_commits() {
    let mut w = world();
    let _a = login(&mut w, 1, A);
    let id = car(&mut w, PARK, 0.);
    board(&mut w, id, 1);
    let moving = advance(&mut w, 1, 1).state;
    assert!(moving.speed_mm_s() > 0);
    w.input(1, 2, gas()).unwrap();
    lethal(&mut w);
    let before = w.frontier_snapshot().unwrap();
    let inventory = w.players[&1].character.inventory.clone();
    let last = i64::MAX as u64 - 1;
    for counter in [last, u64::MAX] {
        w.survival.last_id = counter;
        w.end_life(1);
        assert_eq!(w.players[&1].life_phase(), LifePhase::Fatal);
        assert_eq!(w.frontier_snapshot().unwrap(), before);
        assert_eq!(w.frontier.fleet.driven_by(1).unwrap().id, id);
        assert_eq!(w.frontier.fleet.get(id).unwrap().state, moving);
        assert_eq!(w.players[&1].character.inventory, inventory);
        assert_eq!(w.players[&1].connection.inputs.inbox, [(2, gas())]);
        assert_eq!(w.survival.last_id, counter);
        assert!(w.survival.columns.is_empty());
        assert!(!w.take_survival_dirty());
    }
    w.survival.last_id = last - 1;
    w.end_life(1);
    assert!(w.players[&1].connection.inputs.inbox.is_empty());
    assert!(w.frontier.fleet.driven_by(1).is_none());
    assert_eq!(w.survival.nearby(PARK).next().unwrap().id, last);
    let dir = scratch();
    let restored = save_reopen(&w, &dir.path().join("last.bin"));
    assert_eq!(restored.survival.last_id, last);
}

#[test]
fn driver_cargo_and_profile_errors_precede_the_archive_id_limit() {
    let mut w = world();
    let _a = login(&mut w, 1, A);
    let id = car(&mut w, PARK, 0.);
    change(
        &mut w,
        id,
        Change::Deposit {
            slot: 8,
            item: knife(),
        },
    );
    board(&mut w, id, 1);
    lethal(&mut w);
    w.survival.last_id = i64::MAX as u64 - 1;
    let p = w.players.get_mut(&1).unwrap();
    p.character.death_cause = Some(DeathCause::Dehydration);
    p.character.inventory.slots[4] = Some(knife());
    let error = |w: &VoxelWorld| prepare(w, 1, &w.players[&1]).err().unwrap().to_string();
    assert_eq!(error(&w), "driver tool already in cargo");
    w.players.get_mut(&1).unwrap().character.inventory.slots[4] = None;
    assert_eq!(error(&w), "death cause conflicts with final body state");
    w.players.get_mut(&1).unwrap().character.death_cause = Some(DeathCause::Combat);
    assert_eq!(error(&w), "invalid remains counter");
}
