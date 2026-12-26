use super::*;

#[test]
fn input_and_same_tick_snapshot_do_not_replay_a_rejected_pickup() {
    let (mut w, mut rx) = world();
    let id = corner(&mut w);
    bag(&mut w, CORNER, tool());
    drop_item(&mut w, CORNER, stone(1));
    let before = w.players[&1].character.inventory.clone();
    let generation = w.players[&1].character.life.generation;
    w.input_for_life(1, generation, 1, pick()).unwrap();
    let blocked = frame(&mut w, &mut rx);
    assert_eq!(blocked.seq, 1);
    assert_eq!(blocked.inventory, before);
    assert_eq!(blocked.items.len(), 1);
    assert!(!blocked.survival.unwrap().remains[0].reachable);
    assert!(!w.collect_remains(1));
    assert_eq!(w.survival.columns[&column_at(CORNER)][0].stacks, [tool()]);
    w.frontier.fleet.recover(id, 1).unwrap();
    let idle = frame(&mut w, &mut rx);
    assert_eq!(idle.seq, 1);
    assert_eq!(idle.inventory, before);
    assert!(idle.survival.unwrap().remains[0].reachable);
    w.input_for_life(1, generation, 2, pick()).unwrap();
    let taken = frame(&mut w, &mut rx);
    assert_eq!(taken.seq, 2);
    assert_eq!(taken.inventory.revision, before.revision + 1);
    assert_eq!(taken.inventory.slots[0], Some(tool()));
    assert_eq!(taken.items, blocked.items);
    assert!(taken.survival.unwrap().remains.is_empty());
    w.input_for_life(1, generation, 3, pick()).unwrap();
    let last = frame(&mut w, &mut rx);
    assert_eq!(last.seq, 3);
    assert!(last.items.is_empty());
    assert_eq!(last.inventory.slots[1], Some(stone(1)));
    assert_eq!(last.inventory.revision, before.revision + 2);
}

#[test]
fn ground_skips_hidden_and_exactly_two_metres_then_retains_order_and_full_feedback() {
    let (mut w, _rx) = world();
    corner(&mut w);
    bag(&mut w, CORNER, stone(4));
    drop_item(&mut w, CORNER, stone(1));
    drop_item(&mut w, [-0.5, 15., -2.], stone(1));
    drop_item(&mut w, FRONT, tool());
    drop_item(&mut w, FEET, stone(1));
    let items = w.ground.items_for_test_mut().clone();
    w.players
        .get_mut(&1)
        .unwrap()
        .character
        .inventory
        .slots
        .fill(Some(stone(64)));
    w.action(1, pick());
    assert!(
        w.players[&1].actions.container_error == "物品栏已满，物品留在地面。",
        "Wrong ground item retention warning"
    );
    assert_eq!(w.players[&1].character.inventory.revision, 0);
    assert_eq!(w.ground.items_for_test().clone(), items);
    w.players
        .get_mut(&1)
        .unwrap()
        .character
        .inventory
        .slots
        .fill(None);
    w.action(1, pick());
    assert_eq!(w.players[&1].character.inventory.slots[0], Some(tool()));
    assert!(w.players[&1].actions.container_error.is_empty());
    assert_eq!(
        w.ground.items_for_test().clone(),
        [items[0].clone(), items[1].clone(), items[3].clone()]
    );
    w.action(1, pick());
    w.action(1, pick());
    assert_eq!(w.ground.items_for_test().clone(), items[..2]);
    assert_eq!(w.players[&1].character.inventory.revision, 2);
    assert_eq!(w.players[&1].character.inventory.slots[1], Some(stone(1)));
    assert_eq!(w.survival.columns[&column_at(CORNER)][0].stacks, [stone(4)]);
    assert!(!w.survival_dirty);
    // Moving to the other side does not itself transfer either drop.
    w.players.get_mut(&1).unwrap().character.body.position = [-1.8, 15., 2.];
    assert!(markers(&w)[0].reachable);
    assert_eq!(w.players[&1].character.inventory.revision, 2);
    w.action(1, pick());
    assert_eq!(w.players[&1].character.inventory.slots[1], Some(stone(5)));
    assert_eq!(w.players[&1].character.inventory.revision, 3);
    assert!(w.survival_dirty);
}

#[test]
fn first_reachable_tail_bag_replaces_marker_32_and_preempts_ground_even_when_full() {
    let (mut w, _rx) = world();
    corner(&mut w);
    for _ in 0..32 {
        bag(&mut w, CORNER, stone(1));
    }
    let near = [-0.5, 15., 1.2];
    bag(&mut w, near, tool());
    bag(&mut w, near, stone(3));
    drop_item(&mut w, FEET, stone(1));
    let shown = markers(&w);
    assert_eq!(shown.len(), 32);
    assert!(shown[..31]
        .iter()
        .enumerate()
        .all(|(i, b)| b.id == i as u64 + 1 && !b.reachable));
    assert_eq!((shown[31].id, shown[31].reachable), (33, true));
    w.players
        .get_mut(&1)
        .unwrap()
        .character
        .inventory
        .slots
        .fill(Some(stone(64)));
    w.action(1, pick());
    assert!(
        w.players[&1].actions.container_error == "背包已满，遗物仍留在原地。",
        "Wrong relic retention warning"
    );
    assert_eq!(w.players[&1].character.inventory.revision, 0);
    assert_eq!(markers(&w), shown);
    assert!(!w.survival_dirty);
    w.players.get_mut(&1).unwrap().character.inventory.slots[0] = None;
    w.action(1, pick());
    assert_eq!(w.players[&1].character.inventory.slots[0], Some(tool()));
    assert_eq!(w.players[&1].character.inventory.revision, 1);
    assert_eq!(w.ground.items_for_test().clone().len(), 1);
    assert!(w.survival_dirty);
    assert_eq!(markers(&w)[31].id, 34);
}

#[test]
fn water_only_floats_the_marker_and_range_is_strict() {
    let (mut w, _rx) = world();
    for y in 13..=14 {
        w.terrain.set([-1, y, 0], WATER);
    }
    bag(&mut w, [-0.5, 13., 0.], stone(4));
    bag(&mut w, [-0.5, 13.5, 0.], tool());
    let view = markers(&w);
    assert_eq!(view[0].position, FEET);
    assert_eq!(view[1].position, FEET);
    assert!(!view[0].reachable);
    assert!(view[1].reachable);
    assert!(w.collect_remains(1));
    assert!(!w.collect_remains(1));
    assert_eq!(w.players[&1].character.inventory.slots[0], Some(tool()));
    let remaining = &w.survival.columns[&column_at(FEET)][0];
    assert_eq!(remaining.position, [-0.5, 13., 0.]);
    assert_eq!(remaining.stacks, [stone(4)]);
}

#[test]
fn terrain_and_pump_still_block_but_a_frame_beyond_the_endpoint_does_not() {
    let (mut w, _rx) = world();
    w.players.get_mut(&1).unwrap().character.body.position[2] = 0.4;
    let at = [-0.5, 15., -1.4];
    park(&mut w, [-0.5, 15., -2.6], FRAC_PI_2);
    let enemy = zombie(&mut w, 9, at);
    bag(&mut w, at, stone(2));
    drop_item(&mut w, at, tool());
    let input = PlayerInput {
        attack: true,
        ..pick()
    };
    let denied = |w: &mut VoxelWorld| {
        w.action(1, input);
        assert_eq!(w.npcs.npc(enemy).actor.hp, 30);
        assert_eq!(w.players[&1].character.inventory.revision, 0);
        assert_eq!(w.ground.items_for_test().clone().len(), 1);
        assert!(!w.survival_dirty);
        assert!(!markers(w)[0].reachable);
        assert!(!w.collect_remains(1));
        w.tick += 12;
    };
    for y in [15, 16] {
        w.terrain.set([-1, y, -1], STONE);
    }
    denied(&mut w);
    for y in [15, 16] {
        let cell = [-1, y, -1];
        w.terrain.set(cell, AIR);
        let id = y as u64;
        let pump = crate::assembly::tests::device(id, EquipmentKind::Pump, cell);
        w.terrain.equipment.insert(id, pump);
    }
    denied(&mut w);
    for id in [15, 16] {
        w.terrain.equipment.remove(&id).unwrap();
    }
    assert!(markers(&w)[0].reachable);
    w.action(1, input);
    assert_eq!(w.npcs.npc(enemy).actor.hp, 20);
    assert_eq!(w.players[&1].character.inventory.slots[0], Some(stone(2)));
    w.action(1, pick());
    assert_eq!(w.players[&1].character.inventory.slots[1], Some(tool()));
}

#[test]
fn same_tick_competitor_sees_both_the_removed_crowbar_and_the_kill() {
    use exa_protocol::frontier::ground::INLINE_LIMIT;

    let (mut w, _rx) = world();
    let (tx, _second) = mpsc::channel(32);
    w.register_at(2, tx, [0.25, 15., 0.]).unwrap();
    let mut worn = tool();
    worn.instance.as_mut().unwrap().durability = 1;
    drop_item(&mut w, FRONT, worn);
    // Both players query the spatial index, including after the first removal.
    for _ in 0..=INLINE_LIMIT {
        drop_item(&mut w, [18., 15., 18.], stone(1));
    }
    let enemy = zombie(&mut w, 9, FRONT);
    w.npcs.update(enemy, |n| n.actor.hp = 10);
    let input = PlayerInput {
        pickup: true,
        ..swing(0.)
    };
    let before = w.log.len();
    assert!(matches!(
        w.plan_action(2, input),
        Some(ActionPlan {
            pickup: Some(Pickup::Ground(0)),
            melee: Melee::Hit(target),
        }) if target == enemy
    ));
    w.action(1, input);
    w.action(2, input);

    assert_eq!(w.ground.removed(), [1]);
    assert_eq!(w.ground.items().len(), INLINE_LIMIT + 1);
    assert!(!w.npcs.handles().contains(&enemy));
    for (id, revision, fatigue) in [(1, 2, 5), (2, 0, 0)] {
        let p = &w.players[&id];
        assert!(p.character.inventory.is_empty());
        assert_eq!(p.character.inventory.revision, revision);
        assert_eq!(p.character.recovery.fatigue(), fatigue);
        assert_eq!((p.actions.attack_tick, p.pending_sounds()), (w.tick, 1));
    }
    let log = &w.log[before..];
    assert_eq!(log.len(), 3);
    assert!(log[0].text.contains("picked up"));
    assert!(log[1].text.contains("撬棍已损坏"));
    assert!(log[2].text.contains("defeated"));
}

#[test]
fn marker_limit_preserves_the_prefix_with_a_reachable_bag_or_no_view() {
    let (mut w, _rx) = world();
    bag(&mut w, FRONT, tool());
    for _ in 1..32 {
        bag(&mut w, [-0.5, 15., -4.], stone(1));
    }
    bag(&mut w, FRONT, stone(2));
    let shown = markers(&w);
    assert_eq!(shown.len(), 32);
    assert!(shown[0].reachable);
    assert_eq!(shown[31].id, 32);

    w.frontier.roster = None;
    let unavailable = markers(&w);
    assert_eq!(unavailable.len(), 32);
    assert!(unavailable
        .iter()
        .enumerate()
        .all(|(i, m)| m.id == i as u64 + 1 && !m.reachable));
}
