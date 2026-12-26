use super::*;

#[test]
fn diagonal_frame_causes_a_real_miss_then_hits_wear_and_break_the_tool() {
    let (mut w, _rx) = world();
    let id = corner(&mut w);
    let enemy = zombie(&mut w, 9, CORNER);
    w.players.get_mut(&1).unwrap().character.inventory.slots[0] = Some(tool());
    let attack = swing(-3. * FRAC_PI_4);
    let previous = w.log.len();
    w.action(1, attack);
    let p = &w.players[&1];
    assert_eq!(p.character.inventory.slots[0], Some(tool()));
    assert_eq!(
        (
            p.character.inventory.revision,
            p.character.recovery.fatigue()
        ),
        (0, 0)
    );
    assert_eq!((p.actions.attack_tick, p.pending_sounds()), (100, 1));
    assert_eq!(w.npcs.npc(enemy).actor.hp, 30);
    assert_eq!(w.log.len(), previous);
    w.frontier.fleet.recover(id, 1).unwrap();
    w.tick += 11;
    w.action(1, attack);
    assert_eq!(w.npcs.npc(enemy).actor.hp, 30);
    assert_eq!(w.players[&1].pending_sounds(), 1);
    w.tick += 1;
    w.action(1, attack);
    let p = &w.players[&1];
    assert_eq!(
        (
            p.character.inventory.revision,
            p.character.recovery.fatigue()
        ),
        (1, 5)
    );
    let instance = p.character.inventory.slots[0]
        .as_ref()
        .unwrap()
        .instance
        .unwrap();
    assert_eq!((instance.uuid, instance.durability), ([83; 16], 1));
    assert_eq!(w.npcs.npc(enemy).actor.hp, 20);
    w.tick += 12;
    w.action(1, attack);
    assert!(w.players[&1].character.inventory.slots[0].is_none());
    assert_eq!(w.players[&1].character.inventory.revision, 2);
    assert_eq!(w.npcs.npc(enemy).actor.hp, 10);
    assert!(
        w.log.iter().any(|line| line.text.contains("撬棍已损坏")),
        "Missing broken crowbar notice"
    );
    w.tick += 12;
    w.action(1, attack);
    assert!(!w.npcs.handles().contains(&enemy));
    assert_eq!(w.players[&1].character.recovery.fatigue(), 15);
    assert!(w.log.last().unwrap().text.contains("defeated"));
}

#[test]
fn nearest_visible_enemy_wins_then_lower_actor_id_independent_of_spawn_order() {
    let (mut w, _rx) = world();
    corner(&mut w);
    let hidden = zombie(&mut w, 1, CORNER);
    // Face mostly +Z. Both visible candidates are in the same spatial bucket.
    let high = zombie(&mut w, 5, [-0.875, 15., 2.2]);
    let low = zombie(&mut w, 3, [-0.125, 15., 2.2]);
    let attack = swing(-std::f32::consts::PI + 0.35);
    w.action(1, attack);
    assert_eq!(w.npcs.npc(hidden).actor.hp, 30);
    assert_eq!(w.npcs.npc(high).actor.hp, 30);
    assert_eq!(w.npcs.npc(low).actor.hp, 20);
    w.npcs.update(high, |n| n.body.position = [-0.8, 15., 1.55]);
    w.tick += 12;
    w.action(1, attack);
    assert_eq!(w.npcs.npc(high).actor.hp, 20);
    assert_eq!(w.npcs.npc(low).actor.hp, 20);
}

#[test]
fn occupied_seat_alone_blocks_elevated_melee_and_pickup_segments() {
    let (mut w, _rx) = world();
    let id = board(&mut w, 10);
    let seat = w.frontier.fleet.get(id).unwrap().state.pose.driver_feet();
    let (tx, _other) = mpsc::channel(32);
    w.register_at(10, tx, seat).unwrap();
    // Synthetic airborne endpoints above the chassis. The descending
    // eye-to-centre ray crosses the head, never the frame.
    w.players.get_mut(&1).unwrap().character.body.position[1] += 0.6;
    let enemy = zombie(&mut w, 9, [-0.5, 15.6, -2.4]);
    w.action(1, swing(0.));
    assert_eq!(w.npcs.npc(enemy).actor.hp, 30);
    // High drops isolate the seat. A ground-level ray through its centre
    // would already hit the frame.
    w.players.get_mut(&1).unwrap().character.body.position = [-0.5, 16.25, -0.55];
    let at = [-0.5, 16.25, -1.85];
    bag(&mut w, at, stone(2));
    drop_item(&mut w, at, tool());
    w.action(1, pick());
    assert!(!markers(&w)[0].reachable);
    assert!(!w.collect_remains(1));
    assert_eq!(w.players[&1].character.inventory.revision, 0);
    change(&mut w, id, Change::Leave(10));
    w.players.get_mut(&10).unwrap().character.body.position = [2., 15., -1.2];
    assert!(markers(&w)[0].reachable);
    w.action(1, pick());
    w.action(1, pick());
    assert!(w.ground.items_for_test().is_empty());
    assert_eq!(w.players[&1].character.inventory.slots[1], Some(tool()));
    w.players.get_mut(&1).unwrap().character.body.position = [-0.5, 15.6, 0.];
    w.tick += 12;
    w.action(1, swing(0.));
    assert_eq!(w.npcs.npc(enemy).actor.hp, 20);
}

#[test]
fn ordinary_player_does_not_hide_zombie_and_neither_hides_ground_loot() {
    let (mut w, _rx) = world();
    let (tx, _other) = mpsc::channel(32);
    w.register_at(2, tx, [-0.5, 15., -0.65]).unwrap();
    let enemy = zombie(&mut w, 9, [-0.5, 15., -1.3]);
    drop_item(&mut w, FRONT, stone(1));
    w.action(
        1,
        PlayerInput {
            attack: true,
            ..pick()
        },
    );
    assert!(w.ground.items_for_test().is_empty());
    assert_eq!(w.players[&1].character.inventory.slots[0], Some(stone(1)));
    assert_eq!(w.npcs.npc(enemy).actor.hp, 20);
}

#[test]
fn cooldown_allows_pickup_then_exactly_one_swing_at_tick_limit() {
    let (mut w, _rx) = world();
    let enemy = zombie(&mut w, 9, FRONT);
    w.tick = u64::MAX - 12;
    w.action(1, swing(0.));
    assert_eq!(w.npcs.npc(enemy).actor.hp, 20);

    drop_item(&mut w, FRONT, tool());
    w.tick = u64::MAX - 1;
    w.action(
        1,
        PlayerInput {
            pickup: true,
            ..swing(0.)
        },
    );
    let p = &w.players[&1];
    assert_eq!(p.character.inventory.slots[0], Some(tool()));
    assert_eq!(
        (p.actions.attack_tick, p.pending_sounds()),
        (u64::MAX - 12, 1)
    );

    w.tick = u64::MAX;
    w.action(1, swing(0.));
    w.action(1, swing(0.));
    let p = &w.players[&1];
    assert_eq!((p.actions.attack_tick, p.pending_sounds()), (u64::MAX, 2));
    assert_eq!(p.character.inventory.revision, 2);
    assert_eq!(p.character.recovery.fatigue(), 10);
    assert_eq!(w.npcs.npc(enemy).actor.hp, 10);
}

#[test]
fn hit_breaks_only_the_selected_crowbar_after_picking_up_a_spare() {
    let (mut w, _rx) = world();
    let enemy = zombie(&mut w, 9, FRONT);
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    bag.selected = 3;
    bag.slots[3] = Some(InventoryEntry {
        instance: Some(ItemInstance {
            uuid: [82; 16],
            durability: 1,
        }),
        ..tool()
    });
    drop_item(&mut w, FRONT, tool());
    w.action(
        1,
        PlayerInput {
            pickup: true,
            ..swing(0.)
        },
    );
    let bag = &w.players[&1].character.inventory;
    assert_eq!((bag.selected, bag.revision), (3, 2));
    assert_eq!(bag.slots[0], Some(tool()));
    assert!(bag.slots[3].is_none());
    assert_eq!(w.npcs.npc(enemy).actor.hp, 20);
}

#[test]
fn pickup_using_last_revision_survives_rejected_tool_wear() {
    let (mut w, _rx) = world();
    let enemy = zombie(&mut w, 9, FRONT);
    drop_item(&mut w, FRONT, tool());
    w.players.get_mut(&1).unwrap().character.inventory.revision = i64::MAX as u64 - 1;
    let before = w.log.len();
    w.action(
        1,
        PlayerInput {
            pickup: true,
            ..swing(0.)
        },
    );

    assert!(w.ground.items().is_empty());
    assert_eq!(w.ground.removed(), [1]);
    let p = &w.players[&1];
    assert_eq!(p.character.inventory.revision, i64::MAX as u64);
    assert_eq!(p.character.inventory.slots[0], Some(tool()));
    assert_eq!((p.actions.attack_tick, p.pending_sounds()), (w.tick, 0));
    assert_eq!(p.character.recovery.fatigue(), 0);
    assert_eq!(w.npcs.npc(enemy).actor.hp, 30);
    assert_eq!(w.log.len(), before + 1);
    assert!(w.log.last().unwrap().text.contains("picked up"));
}

#[test]
fn invalid_held_crowbar_consumes_only_cooldown() {
    let (mut w, _rx) = world();
    let enemy = zombie(&mut w, 9, FRONT);
    let before = w.log.len();
    for instance in [
        None,
        Some(ItemInstance {
            uuid: [83; 16],
            durability: 0,
        }),
    ] {
        let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
        bag.slots[0] = Some(InventoryEntry { instance, ..tool() });
        let saved = bag.clone();
        w.action(1, swing(0.));
        let p = &w.players[&1];
        assert_eq!(p.character.inventory, saved);
        assert_eq!((p.actions.attack_tick, p.pending_sounds()), (w.tick, 0));
        assert_eq!(p.character.recovery.fatigue(), 0);
        assert_eq!(w.npcs.npc(enemy).actor.hp, 30);
        assert_eq!(w.log.len(), before);
        w.tick += 12;
    }
}
