use super::*;

fn world() -> (VoxelWorld, Peer) {
    let mut w = VoxelWorld::fixture(SEED);
    w.mode = GameMode::Survival;
    w.tick = 41;
    w.npcs.clear();
    let peer = login(&mut w, 1);
    (w, peer)
}

#[test]
fn execution_ack_is_independent_of_both_clocks_and_received_input() {
    let (mut w, mut peer) = world();
    for seq in 1..=2 {
        w.input_for_life(1, 1, seq, PlayerInput::default()).unwrap();
    }
    w.tick();
    let first = receive(&mut peer);
    let frame = roundtrip(&mut w, 1, &first);
    assert_eq!(
        (frame.tick, frame.clock.elapsed_ticks(), first.seq),
        (42, 1, 1)
    );
    let mut premature = first.clone();
    premature.seq = 2;
    assert!(w.frontier_frame(1, &premature).is_err());
    w.tick();
    let second = receive(&mut peer);
    assert_eq!(second.seq, 2);
    assert!(w
        .frontier_frame(1, &first)
        .unwrap_err()
        .to_string()
        .contains("sequence"));
    roundtrip(&mut w, 1, &second);
    w.tick();
    let idle = receive(&mut peer);
    let frame = roundtrip(&mut w, 1, &idle);
    assert_eq!(
        (frame.tick, frame.clock.elapsed_ticks(), idle.seq),
        (44, 3, 2)
    );
    assert_eq!(private(&frame).elapsed_ticks, 3);
}

#[test]
fn mismatches_reject_the_entire_pair_without_changing_authority() {
    let (mut w, mut peer) = world();
    w.tick();
    let original = receive(&mut peer);
    let frame = roundtrip(&mut w, 1, &original);
    assert!(w.frontier_frame(9, &original).is_err());
    for change in [
        |s: &mut Snapshot3d| s.body.position[0] += 0.25,
        |s: &mut Snapshot3d| s.body.velocity[1] += 0.25,
        |s: &mut Snapshot3d| s.body.grounded = !s.body.grounded,
        |s: &mut Snapshot3d| s.flying = !s.flying,
        |s: &mut Snapshot3d| s.hp -= 1,
        |s: &mut Snapshot3d| s.inventory.revision += 1,
        |s: &mut Snapshot3d| s.survival.as_mut().unwrap().life.generation += 1,
        |s: &mut Snapshot3d| s.survival.as_mut().unwrap().death_cause = Some(DeathCause::Combat),
        |s: &mut Snapshot3d| s.survival = None,
        |s: &mut Snapshot3d| s.actors.clear(),
    ] {
        let mut bad = original.clone();
        change(&mut bad);
        assert!(w.frontier_frame(1, &bad).is_err());
    }
    // The body and actor can agree with one another but disagree with the world.
    let mut shifted = original.clone();
    shifted.body.position[0] += 1.;
    shifted.actors[0].position = shifted.body.position;
    assert!(w.frontier_frame(1, &shifted).is_err());

    let clock = w.clock;
    w.clock.advance_tick();
    assert!(
        w.frontier_frame(1, &original).is_err(),
        "stale roster clock even without residents"
    );
    w.clock = clock;
    let tick = w.tick;
    for invalid in [0, i64::MAX as u64 + 1] {
        w.tick = invalid;
        assert!(w.frontier_frame(1, &original).is_err());
    }
    w.tick = tick;
    let p = w.players.get_mut(&1).unwrap();
    let uuid = p.profile.uuid.replace([9; 16]);
    assert!(w.frontier_frame(1, &original).is_err());
    w.players.get_mut(&1).unwrap().profile.uuid = uuid;
    assert_eq!(roundtrip(&mut w, 1, &original), frame);
    assert!(peer.is_empty());
}

#[test]
fn anonymous_survival_registration_cannot_publish_a_frame() {
    let mut w = VoxelWorld::fixture(SEED);
    w.mode = GameMode::Survival;
    w.npcs.clear();
    let (tx, peer) = mpsc::channel(4);
    w.register_player(1, tx).unwrap();
    let original = w.rejected_step(1);
    assert!(original.survival.is_some());
    assert!(w.frontier_frame(1, &original).is_err());
    w.tick();
    assert_eq!(w.player_count(), 0);
    assert!(peer.is_closed() && peer.is_empty());
}

fn assert_same_recipient(w: &VoxelWorld, snapshot: &Snapshot3d) {
    let p = &w.players[&1];
    assert_eq!(p.profile.uuid, Some([1; 16]));
    assert_eq!(p.character.body, snapshot.body);
    assert_eq!(p.character.hp, snapshot.hp);
    assert_eq!(p.character.inventory, snapshot.inventory);
    assert_eq!(w.survival_view_for(1, p), snapshot.survival);
}

#[test]
fn retired_viewer_without_residents_rejects_a_stale_roster_clock() {
    let (mut w, mut peer) = world();
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.tick();
    let snapshot = receive(&mut peer);
    assert!(w.awaiting_successor(1));
    assert_eq!(
        snapshot.survival.as_ref().unwrap().life.died_at,
        Some(w.clock)
    );
    assert!(snapshot.actors.iter().all(|actor| actor.id != 1));
    let valid = roundtrip(&mut w, 1, &snapshot);
    assert!(valid.scene.residents().is_empty() && valid.notices.rows().is_empty());
    assert!(valid.private.is_none());
    let before = w.frontier_snapshot().unwrap();
    let dirty = w.survival_dirty;

    // Keep both world clocks legal and leave the actual roster one step behind.
    w.clock.advance_tick();
    assert_eq!(w.clock.elapsed_ticks(), before.roster.as_of + 1);
    assert!(w.clock.elapsed_ticks() <= w.tick);
    let result = w.frontier_frame(1, &snapshot);
    assert_eq!(w.clock.elapsed_ticks(), before.roster.as_of + 1);
    w.clock = valid.clock;

    assert_same_recipient(&w, &snapshot);
    assert_eq!(w.frontier_snapshot().unwrap(), before);
    assert_eq!(w.survival_dirty, dirty);
    assert_eq!(roundtrip(&mut w, 1, &snapshot), valid);
    assert!(peer.is_empty());
    assert!(result.unwrap_err().to_string().contains("InvalidClock"));
}

#[test]
fn living_viewer_rejects_another_seed_with_the_same_life_and_calendar() {
    let (mut w, mut peer) = world();
    w.tick();
    let snapshot = receive(&mut peer);
    let valid = roundtrip(&mut w, 1, &snapshot);
    assert_eq!(private(&valid).player_id, 1);
    assert!(valid.scene.residents().is_empty() && valid.notices.rows().is_empty());
    let before = w.frontier_snapshot().unwrap();
    assert_eq!(before.roster.seed, w.world_seed);
    assert_eq!(before.roster.as_of, w.clock.elapsed_ticks());
    let dirty = w.survival_dirty;

    // Alter only the world's expected seed, not the player's roster binding.
    w.world_seed ^= 1;
    let result = w.frontier_frame(1, &snapshot);
    assert_eq!(w.world_seed, before.roster.seed ^ 1);
    w.world_seed = before.roster.seed;

    assert_same_recipient(&w, &snapshot);
    assert_eq!(w.frontier_snapshot().unwrap(), before);
    assert_eq!(w.survival_dirty, dirty);
    assert_eq!(roundtrip(&mut w, 1, &snapshot), valid);
    assert!(peer.is_empty());
    assert!(result.unwrap_err().to_string().contains("WrongSeed"));
}
