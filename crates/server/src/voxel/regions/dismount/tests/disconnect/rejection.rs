use super::*;

#[test]
fn v29_disconnect_invalid_seat_profile_or_capture_preserves_both_bindings_and_old_save() {
    let dir = scratch();
    let path = dir.path().join("good.bin");
    let mut w = world();
    let _first = login(&mut w, 7, A);
    // Keep a peer online while seeding A's previous profile. Otherwise
    // the last-player logout itself already invalidates industrial jobs.
    let _b = login(&mut w, 2, B);
    w.unregister_player(7);
    let _a = login(&mut w, 1, A);
    assert!(!w.industry.interrupted_for_test() && !w.survival_dirty);
    let first = loaded_car(&mut w);
    let second = car(&mut w, [33.5, 7., 36.5], 0.);
    board(&mut w, first, 1);
    board(&mut w, second, 2);
    advance_queued(&mut w, 1, 1);
    w.input(1, 2, gas()).unwrap();
    w.save(&path).unwrap();
    let manifest = fs::read(&path).unwrap();
    let old = w.saved_players.clone();
    let fleet = w.frontier.fleet.snapshot();
    let car = w.frontier.fleet.driven_by(1).unwrap().state;
    let other = profile(&w, 2);
    let p = &w.players[&1];
    let (body, life, needs, inventory) = (
        p.character.body,
        p.character.life,
        p.character.needs,
        p.character.inventory.clone(),
    );
    let other_seat = w.players[&2].character.body.position;
    w.saved_players.get_mut(&A).unwrap().uuid = B;
    let mismatched = w.saved_players.clone();
    w.unregister_player(1);
    assert_eq!(w.saved_players, mismatched);
    assert_eq!(w.player_count(), 2);
    assert_eq!(w.frontier.fleet.driven_by(1).unwrap().state, car);
    w.saved_players.get_mut(&A).unwrap().uuid = A;
    for fault in 0..10 {
        let p = w.players.get_mut(&1).unwrap();
        match fault {
            0 => p.profile.uuid = None,
            1 => p.profile.uuid = Some(B),
            2 => p.character.life.generation += 1,
            3 => p.character.body.position = other_seat,
            4 => p.character.body.velocity[0] = f32::NAN,
            5 => p.character.inventory.selected = u8::MAX,
            6 => p.character.inventory.slots[4] = Some(knife()),
            7 => p.character.needs = needs::Needs::new(2),
            8 => w.terrain.set([40, 6, 30], AIR),
            _ => w.terrain.set([40, 9, 30], STONE),
        }
        w.unregister_player(1);
        assert_eq!(w.player_count(), 2, "fault {fault}");
        assert_eq!(w.frontier.fleet.snapshot(), fleet);
        assert_eq!(w.frontier.fleet.driven_by(1).unwrap().state, car);
        assert_eq!(w.frontier.fleet.driven_by(2).unwrap().id, second);
        assert_eq!(w.frontier.fleet.get(first).unwrap().driver, Some(1));
        assert_eq!(w.frontier.fleet.get(second).unwrap().driver, Some(2));
        assert_eq!(w.saved_players, old);
        assert_eq!(profile(&w, 2), other);
        assert!(!w.industry.interrupted_for_test() && !w.take_survival_dirty());
        let p = w.players.get_mut(&1).unwrap();
        assert_eq!(p.connection.inputs.inbox[0], (2, gas()));
        p.profile.uuid = Some(A);
        p.character.body = body;
        p.character.life = life;
        p.character.needs = needs;
        p.character.inventory.clone_from(&inventory);
        w.terrain.set([40, 6, 30], GRASS);
        w.terrain.set([40, 9, 30], AIR);
    }
    assert_eq!(fs::read(&path).unwrap(), manifest);
    assert_eq!(
        VoxelWorld::load(&path).unwrap().frontier.fleet.snapshot(),
        fleet
    );
    let saved = offline(&w, Some(exit(&w, 1).unwrap()));
    w.unregister_player(1);
    assert_eq!(w.saved_players[&A], saved);
    assert_eq!(w.player_count(), 1);
}

#[test]
fn v29_disconnect_successor_supersedes_stale_profile_and_old_logout_cannot_unseat_relogin() {
    let dir = scratch();
    let mut w = world();
    let _first = login(&mut w, 7, A);
    w.unregister_player(7);
    let old = w.saved_players[&A].clone();
    let _rx = login(&mut w, 1, A);
    // A pedestrian death before boarding. No driver death handling here.
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.end_life(1);
    w.new_character(1, 1);
    let p = &w.players[&1];
    assert_eq!(p.character.life.generation, 2);
    assert_eq!(w.survival.lives[&A].generation, 1);
    assert_eq!(w.saved_players[&A], old);
    assert!(w.take_survival_dirty());
    let id = loaded_car(&mut w);
    board(&mut w, id, 1);
    w.input_for_life(1, 2, 1, gas()).unwrap();
    let saved = offline(&w, Some(exit(&w, 1).unwrap()));
    assert_ne!(old.inventory, saved.inventory);
    let survival = w.captured_survival().unwrap();
    w.unregister_player(1);
    assert!(w.take_survival_dirty());
    assert_eq!(w.saved_players[&A], saved);
    assert_eq!(w.survival.lives[&A].generation, 2);
    assert_eq!(
        rmp_serde::to_vec(&w.survival).unwrap(),
        rmp_serde::to_vec(&survival).unwrap()
    );
    let _again = login(&mut w, 3, A);
    assert_eq!(profile(&w, 3), saved);
    board(&mut w, id, 3);
    w.input_for_life(3, 1, 1, gas()).unwrap();
    assert!(w.players[&3].connection.inputs.inbox.is_empty());
    w.input_for_life(3, 2, 2, gas()).unwrap();
    let before = w.frontier_snapshot().unwrap();
    w.unregister_player(1);
    assert_eq!(w.players[&3].connection.inputs.inbox[0], (2, gas()));
    assert_eq!(w.frontier.fleet.driven_by(3).unwrap().id, id);
    assert_eq!(w.frontier_snapshot().unwrap(), before);
    assert!(!w.take_survival_dirty());
    w.unregister_player(3);
    let mut loaded = save_reopen(&w, &dir.path().join("next.bin"));
    let _new = login(&mut loaded, 4, A);
    assert_eq!(loaded.players[&4].character.life.generation, 2);
    assert_eq!(profile(&loaded, 4), saved);
}

#[test]
fn v29_disconnect_sandbox_and_survival_pedestrians_keep_motion() {
    for mode in [GameMode::Sandbox, GameMode::Survival] {
        let mut w = world();
        w.mode = mode;
        let _rx = login(&mut w, 1, A);
        let p = w.players.get_mut(&1).unwrap();
        p.character.body.velocity = [1., 2., 0.];
        p.character.body.grounded = false;
        let before = profile(&w, 1);
        w.unregister_player(999);
        assert_eq!(w.player_count(), 1);
        assert!(!w.industry.interrupted_for_test());
        w.unregister_player(1);
        w.unregister_player(1);
        assert_eq!(w.saved_players[&A], before);
        assert_eq!(w.player_count(), 0);
        assert!(!w.take_survival_dirty());
        assert!(w.industry.interrupted_for_test());
        let _again = login(&mut w, 2, A);
        assert_eq!(profile(&w, 2), before);
    }
}
