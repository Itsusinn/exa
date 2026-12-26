use super::*;

const LAST: u64 = i64::MAX as u64 - 1;

#[test]
fn failed_death_and_delivery_cannot_publish_an_unsettled_offline_profile() {
    let (mut w, mut rx) = tests::fixture();
    let dir = crate::test_dir("unsettled-death");
    let path = dir.path().join("world.bin");
    w.survival.last_id = LAST;
    w.save(&path).unwrap();
    let saved = crate::archive_io::snapshot_files(dir.path());
    let uuid = [1; 16];
    let p = w.players.get_mut(&1).unwrap();
    let (stop, mut disconnected) = tokio::sync::oneshot::channel();
    p.connection.disconnect = Some(stop);
    let inventory = p.character.inventory.clone();
    p.hurt(injury::Damage::OutOfWorld);
    w.tick();

    // The unpublishable frame terminates transport, but commits no offline owner.
    assert!(disconnected.try_recv().is_ok());
    w.unregister_player(1);
    assert!(w.players.contains_key(&1));
    assert_eq!(w.players[&1].life_phase(), LifePhase::Fatal);
    assert_eq!(w.players[&1].character.inventory, inventory);
    assert!(!w.saved_players.contains_key(&uuid));
    assert!(!w.survival.lives.contains_key(&uuid));
    assert!(w.survival.columns.is_empty());
    assert!(w.save(&path).is_err());
    assert_eq!(crate::archive_io::snapshot_files(dir.path()), saved);
    let delivered: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
        .filter_map(|event| match event {
            ServerMessage::World3d(frame) => Some(frame.snapshot.hp),
            _ => None,
        })
        .collect();
    assert_eq!(delivered, [w.players[&2].character.hp]);

    // Simulate successful retry after resolving the failed precondition.
    w.survival.last_id = LAST - 1;
    w.tick();
    w.unregister_player(1);
    assert!(!w.players.contains_key(&1));
    assert!(w.saved_players[&uuid].inventory.is_empty());
    w.save(&path).unwrap();
    let reopened = VoxelWorld::load(&path).unwrap();
    assert!(reopened.survival.lives[&uuid].died_at.is_some());
    let bags = reopened
        .survival
        .columns
        .values()
        .flatten()
        .collect::<Vec<_>>();
    assert_eq!(bags.len(), 1);
    assert_eq!(bags[0].id, LAST);
    assert!(bags[0].stacks.iter().eq(inventory.iter()));
}

#[test]
fn exhausted_remains_counter_preserves_fallen_survivor_until_retry() {
    let (mut w, _rx) = tests::fixture();
    let input = PlayerInput {
        pickup: true,
        ..Default::default()
    };
    w.input(1, 1, input).unwrap();
    let p = w.players.get_mut(&1).unwrap();
    p.actions.open_container = Some([1, 2, 3]);
    p.character.body.position[1] = -3.;
    p.character.body.velocity[1] = -5.;
    p.hurt(injury::Damage::OutOfWorld);
    let body = p.character.body;
    let life = p.character.life;
    let inventory = p.character.inventory.clone();
    for counter in [LAST, i64::MAX as u64, u64::MAX] {
        w.survival.last_id = counter;
        w.end_life(1);
        assert_eq!(w.survival.last_id, counter);
        assert!(w.survival.columns.is_empty());
        assert!(!w.take_survival_dirty());
        let p = &w.players[&1];
        assert_eq!(p.life_phase(), LifePhase::Fatal);
        assert_eq!(p.character.life, life);
        assert_eq!(p.character.death_cause, Some(DeathCause::OutOfWorld));
        assert_eq!(p.character.body.position, body.position);
        assert_eq!(p.character.body.velocity, body.velocity);
        assert_eq!(p.character.inventory, inventory);
        assert_eq!(p.connection.inputs.inbox, [(1, input)]);
        assert_eq!(p.actions.open_container, Some([1, 2, 3]));
        w.frontier
            .roster
            .as_ref()
            .unwrap()
            .check_life([1; 16], life)
            .unwrap();
    }

    w.survival.last_id = LAST - 1;
    w.end_life(1);
    assert!(w.take_survival_dirty());
    w.end_life(1);
    assert!(!w.take_survival_dirty());
    assert!(w.awaiting_successor(1));
    let p = &w.players[&1];
    assert!(p.character.inventory.is_empty());
    assert!(p.connection.inputs.inbox.is_empty());
    assert_eq!(p.actions.open_container, None);
    let position = p.character.body.position;
    assert!(valid_position(position));
    let dir = crate::test_dir("last-remains");
    let path = dir.path().join("world.bin");
    w.save(&path).unwrap();
    let reopened = VoxelWorld::load(&path).unwrap();
    assert_eq!(reopened.survival.last_id, LAST);
    let [bag] = reopened.survival.columns[&column_at(position)].as_slice() else {
        panic!("expected one remains bag");
    };
    assert_eq!(bag.id, LAST);
    assert_eq!(bag.position, position);
    assert!(bag.stacks.iter().eq(inventory.iter()));
}

#[test]
fn empty_pack_on_foot_needs_no_remains_id() {
    let (mut w, _rx) = tests::fixture();
    w.survival.last_id = LAST;
    let p = w.players.get_mut(&1).unwrap();
    p.character.inventory.slots.fill(None);
    p.hurt(injury::Damage::OutOfWorld);
    w.end_life(1);
    assert!(w.awaiting_successor(1));
    assert!(w.take_survival_dirty());
    assert_eq!(w.survival.last_id, LAST);
    assert!(w.survival.columns.is_empty());
}
