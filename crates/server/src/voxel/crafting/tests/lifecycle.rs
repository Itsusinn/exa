use super::*;

fn save_dir() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r5-d2a-validation/worlds");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn reopen(path: &Path) -> (VoxelWorld, Receiver) {
    let mut loaded = VoxelWorld::load(path).unwrap();
    let (tx, queue) = mpsc::channel(1024);
    loaded
        .register_profile(1, [1; 16], "Alice".into(), tx)
        .unwrap();
    (loaded, queue)
}

#[test]
fn last_tick_enemy_damage_and_death_preempt_settlement_and_successor_starts_fresh() {
    for lethal in [false, true] {
        let (mut w, mut rx) = world();
        stock(
            &mut w,
            [tool(CROWBAR, 51, 20), tool(HAMMER, 52, 30), stack(SCRAP, 1)],
        );
        submit(
            &mut w,
            CraftAction::SelectProfession {
                profession: Profession::Medic,
            },
        );
        assert!(w.take_survival_dirty());
        let action = last_tick(&mut w, &mut rx, REPAIR, Some(0));
        let before = facts(&w);
        let hp = if lethal { 4 } else { 100 };
        w.players.get_mut(&1).unwrap().character.hp = hp;
        w.spawn_test_npc(0, [28.5, 7., 31.2]);
        advance(&mut w, &mut rx, 1);
        assert_ended(&w, action.action_id, CraftStatus::Interrupted);
        assert_eq!(w.players[&1].character.hp, hp - 4);
        assert_eq!(w.awaiting_successor(1), lethal);
        assert_eq!(w.craft_view(1).unwrap().progression, before.1);
        assert_eq!(w.restored_instances.registered_count(), before.2);
        if !lethal {
            assert_eq!(facts(&w), before);
            continue;
        }
        assert!(w.take_survival_dirty());
        assert_eq!(
            w.players[&1].character.death_cause,
            Some(DeathCause::Combat)
        );
        assert!(w.players[&1].character.inventory.iter().next().is_none());
        w.npcs.clear();
        let dead = w.craft_view(1).unwrap();
        let delayed = request(
            &w,
            1,
            100,
            CraftAction::SelectProfession {
                profession: Profession::Carpenter,
            },
        );
        w.craft_request(1, delayed.clone());
        advance(&mut w, &mut rx, 4);
        assert_eq!(w.craft_view(1).unwrap(), dead);
        let remains = w.survival_view(&w.players[&1]).unwrap().remains;
        assert_eq!(remains.len(), 1);
        assert_eq!(remains[0].stacks, 3);
        assert!(!w.survival_dirty);
        w.new_character(1, 1);
        let fresh = w.craft_view(1).unwrap();
        assert_eq!(fresh.progression, Progression::new(2).unwrap());
        assert_eq!(fresh.request_id, 0);
        assert!(fresh.active.is_none() && fresh.result.is_none());
        w.craft_request(1, delayed);
        assert_eq!(w.craft_view(1).unwrap(), fresh);
        let starter = w.players[&1].character.inventory.clone();
        let event = submit(
            &mut w,
            CraftAction::SelectProfession {
                profession: Profession::Mechanic,
            },
        );
        assert_eq!((event.request_id, event.status), (1, CraftStatus::Success));
        assert_eq!(w.players[&1].character.inventory, starter);
        assert_eq!(
            w.players[&1]
                .character
                .progression
                .experience(Skill::Mechanics),
            10
        );
        assert_eq!(
            w.players[&1]
                .character
                .progression
                .experience(Skill::FirstAid),
            0
        );
        // Retrieve through the real remains path and verify every original stack and UUID.
        assert!(w.collect_remains(1));
        assert!(w.survival_view(&w.players[&1]).unwrap().remains.is_empty());
        for original in before.0.iter() {
            assert!(w.players[&1]
                .character
                .inventory
                .iter()
                .any(|e| e == original));
        }
    }
}

#[test]
fn two_profiles_craft_independently_on_the_same_tick() {
    let (mut w, mut rx) = world();
    let tx = w.players[&1].connection.tx.clone();
    w.register_profile(2, [2; 16], "Bob".into(), tx).unwrap();
    stock(&mut w, [stack(STONE_ID, 1), stack(PLANK_ID, 1)]);
    w.players.get_mut(&2).unwrap().character.inventory = w.players[&1].character.inventory.clone();
    let count = w.restored_instances.registered_count();
    let a = begin(&mut w, KNIFE, None);
    assert!(w.craft_view(2).unwrap().active.is_none());
    w.craft_request(2, request(&w, 2, 1, start(KNIFE, None)));
    assert_eq!(w.craft_view(2).unwrap().active.as_ref(), Some(&a));
    advance(&mut w, &mut rx, a.total_ticks - 1);
    let cancel = request(&w, 1, 2, CraftAction::Cancel { action_id: 1 });
    w.craft_request(2, cancel);
    for id in [1, 2] {
        let view = w.craft_view(id).unwrap();
        assert_eq!(view.request_id, 1);
        assert_eq!(view.active.unwrap().remaining_ticks, 1);
    }
    let bob = w.players[&2].character.inventory.clone();
    w.input(
        2,
        1,
        PlayerInput {
            jump: true,
            ..Default::default()
        },
    )
    .unwrap();
    advance(&mut w, &mut rx, 1);
    assert_ended(&w, 1, CraftStatus::Success);
    assert_eq!(
        w.craft_view(2).unwrap().result.unwrap().status,
        CraftStatus::Interrupted
    );
    assert_eq!(w.players[&2].character.inventory, bob);
    assert_eq!(
        w.players[&2].character.progression,
        Progression::new(1).unwrap()
    );
    assert_eq!(w.players[&1].character.inventory.revision, 1);
    assert_eq!(
        w.players[&1]
            .character
            .progression
            .experience(Skill::Carpentry),
        2
    );
    assert_eq!(w.restored_instances.registered_count(), count + 1);
}

#[test]
fn old_connection_request_cannot_reach_a_new_session() {
    let (mut w, mut rx) = world();
    stock(&mut w, [stack(WOOD_ID, 1)]);
    submit(
        &mut w,
        CraftAction::SelectProfession {
            profession: Profession::Carpenter,
        },
    );
    let action = last_tick(&mut w, &mut rx, PLANKS, None);
    let old = request(&w, 1, 3, start(PLANKS, None));
    let before = facts(&w);
    let tx = w.players[&1].connection.tx.clone();
    w.unregister_player(1);
    assert!(w.craft_view(1).is_none());
    w.register_profile(2, [1; 16], "Alice".into(), tx).unwrap();
    w.craft_request(1, old.clone());
    w.craft_request(2, old);
    advance(&mut w, &mut rx, action.total_ticks + 1);
    let view = w.craft_view(2).unwrap();
    assert_eq!(view.request_id, 0);
    assert!(view.active.is_none() && view.result.is_none());
    assert_eq!(view.progression, before.1);
    assert_eq!(w.players[&2].character.inventory, before.0);
    assert_eq!(w.restored_instances.registered_count(), before.2);
    w.craft_request(2, request(&w, 2, 1, start(PLANKS, None)));
    assert_eq!(w.craft_view(2).unwrap().active.unwrap().action_id, 1);
}

#[test]
fn closed_receiver_before_the_last_tick_cannot_finish_a_tool_on_disconnect() {
    let (mut w, mut rx) = world();
    stock(&mut w, [stack(STONE_ID, 1), stack(PLANK_ID, 1)]);
    last_tick(&mut w, &mut rx, KNIFE, None);
    let before = facts(&w);
    drop(rx);
    assert!(w.craft_view(1).is_none());
    w.craft_request(1, request(&w, 1, 2, CraftAction::Cancel { action_id: 1 }));
    assert_eq!(w.players[&1].actions.craft_request_id, 1);
    w.tick();
    assert!(!w.players.contains_key(&1));
    let (tx, _rx) = mpsc::channel(1024);
    w.register_profile(2, [1; 16], "Alice".into(), tx).unwrap();
    assert_eq!(w.players[&2].character.inventory, before.0);
    assert_eq!(w.players[&2].character.progression, before.1);
    assert_eq!(w.restored_instances.registered_count(), before.2);
    assert!(!w.survival_dirty);
}

#[test]
fn saves_restore_only_profession_and_committed_inventory_and_practice() {
    let dir = save_dir();
    let (mut w, mut rx) = world();
    stock(&mut w, [stack(STONE_ID, 1), stack(PLANK_ID, 1)]);
    submit(
        &mut w,
        CraftAction::SelectProfession {
            profession: Profession::Carpenter,
        },
    );
    let action = last_tick(&mut w, &mut rx, KNIFE, None);
    for finished in [false, true] {
        if finished {
            advance(&mut w, &mut rx, 1);
            assert_ended(&w, action.action_id, CraftStatus::Success);
        }
        let path = dir
            .path()
            .join(if finished { "after.bin" } else { "during.bin" });
        w.save(&path).unwrap();
        let (mut loaded, mut queue) = reopen(&path);
        let view = loaded.craft_view(1).unwrap();
        assert_eq!(view.request_id, 0);
        assert!(view.active.is_none() && view.result.is_none());
        assert_eq!(view.progression.profession(), Some(Profession::Carpenter));
        assert_eq!(
            view.progression.experience(Skill::Carpentry),
            if finished { 12 } else { 10 }
        );
        advance(&mut loaded, &mut queue, action.total_ticks + 1);
        assert_eq!(loaded.craft_view(1).unwrap(), view);
        let bag = &loaded.players[&1].character.inventory;
        assert_eq!(bag.slots, w.players[&1].character.inventory.slots);
        assert_eq!(bag.revision, 0);
        if finished {
            let knife = bag
                .iter()
                .find(|e| e.item_id == "exa:craft/stone_knife")
                .unwrap();
            assert!(loaded
                .restored_instances
                .contains(&knife.instance.unwrap().uuid));
        } else {
            assert_eq!(bag.slots[0], Some(stack(STONE_ID, 1)));
            assert_eq!(bag.slots[1], Some(stack(PLANK_ID, 1)));
        }
    }
}

#[test]
fn dead_profile_keeps_practice_on_disk_only_until_succession() {
    let dir = save_dir();
    let path = dir.path().join("dead.bin");
    let (mut w, mut rx) = world();
    stock(&mut w, [stack(WOOD_ID, 2)]);
    submit(
        &mut w,
        CraftAction::SelectProfession {
            profession: Profession::Medic,
        },
    );
    let action = begin(&mut w, PLANKS, None);
    advance(&mut w, &mut rx, action.total_ticks);
    assert_ended(&w, action.action_id, CraftStatus::Success);
    let old = w.craft_view(1).unwrap().progression;
    assert_eq!(old.experience(Skill::Carpentry), 2);
    assert_eq!(old.experience(Skill::FirstAid), 10);
    last_tick(&mut w, &mut rx, PLANKS, None);
    w.players.get_mut(&1).unwrap().character.hp = 4;
    w.spawn_test_npc(0, [28.5, 7., 31.2]);
    advance(&mut w, &mut rx, 1);
    assert!(w.awaiting_successor(1));
    w.npcs.clear();
    w.save(&path).unwrap();
    let (mut loaded, _rx) = reopen(&path);
    let dead = loaded.craft_view(1).unwrap();
    assert_eq!(dead.progression, old);
    assert!(dead.active.is_none() && dead.result.is_none());
    loaded.craft_request(1, request(&loaded, 1, 1, start(PLANKS, None)));
    assert_eq!(loaded.craft_view(1).unwrap(), dead);
    loaded.new_character(1, 1);
    let fresh = loaded.craft_view(1).unwrap();
    assert_eq!(fresh.progression, Progression::new(2).unwrap());
    assert_eq!(fresh.request_id, 0);
    let next = dir.path().join("successor.bin");
    loaded.save(&next).unwrap();
    let (reloaded, _queue) = reopen(&next);
    assert_eq!(reloaded.craft_view(1).unwrap(), fresh);
    assert_eq!(
        reloaded
            .survival_view(&reloaded.players[&1])
            .unwrap()
            .remains
            .len(),
        1
    );
}
