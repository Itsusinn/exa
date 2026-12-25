use super::*;

#[test]
fn competing_pickups_late_join_and_discarded_candidates_share_one_ordered_world() {
    let mut w = world(INLINE_LIMIT + 4);
    w.ground.items_for_test_mut()[3].position = FEET;
    w.ground.items_for_test_mut()[3].id = u32::MAX;
    tool(&mut w.ground.items_for_test_mut()[3], 77);
    w.ground.items_for_test_mut()[7].id = 0;
    w.ground.items_for_test_mut()[7].position = [34.5, 7., 31.5];
    let mut a = join(&mut w, 7, [31.5, 7., 31.5]);
    let mut b = join(&mut w, 2, FEET);
    step(&mut w);
    receive(&w, &mut a);
    receive(&w, &mut b);
    let start = first(&w, 7);
    let other = first(&w, 2).next;
    let mut public = start
        .pages
        .into_iter()
        .flat_map(GroundPage::into_rows)
        .collect::<Vec<_>>();
    let tool = public.remove(3);
    w.input(7, 1, pick()).unwrap();
    w.input(2, 1, pick()).unwrap();
    w.input(2, 2, pick()).unwrap();
    let mut c = join(&mut w, 8, [33.5, 7., 31.5]);
    step(&mut w);
    let loser = receive(&w, &mut a);
    let winner = receive(&w, &mut b);
    let observer = receive(&w, &mut c);
    assert_eq!((w.tick, w.clock.elapsed_ticks(), winner.seq), (43, 2, 1));
    assert!(loser.inventory.is_empty());
    assert_eq!(
        winner.inventory.slots[0].as_ref().unwrap().instance,
        tool.instance
    );
    assert!(observer.items.is_empty());
    assert_eq!(c.rows, public);
    assert_eq!(w.ground.removed(), [u32::MAX]);
    let discarded = w.ground_frame(7, Some(start.next)).unwrap();
    let late = first(&w, 8);
    assert_eq!(late.pages[0].rows(), public);
    let b1 = delta(&w, other, &[u32::MAX]);
    assert_eq!(w.ground_frame(7, Some(start.next)).unwrap(), discarded);

    // Only the first player drops the candidate. It must not advance the
    // connection or allow a skipped step to be disguised as a fresh delta.
    w.players.get_mut(&2).unwrap().character.body.position = [34.5, 7., 31.5];
    step(&mut w);
    assert!(w.ground_frame(7, Some(start.next)).is_err());
    assert_eq!(receive(&w, &mut b).seq, 2);
    receive(&w, &mut a);
    receive(&w, &mut c);
    assert_eq!(public.remove(6).id, 0);
    assert_eq!(w.ground.items_for_test().clone(), public);
    let b2 = delta(&w, b1, &[0]);
    let c2 = delta(&w, late.next, &[0]);
    step(&mut w);
    for rx in [&mut a, &mut b, &mut c] {
        receive(&w, rx);
    }
    assert!(w.ground.removed().is_empty());
    delta(&w, c2, &[]);
    delta(&w, b2, &[]);
}

#[test]
fn blocked_full_exhausted_and_attack_only_actions_emit_empty_deltas() {
    let mut w = world(INLINE_LIMIT + 2);
    let mut rx = join(&mut w, 1, [30.15, 7., 31.5]);
    w.ground.items_for_test_mut()[0].position = [32.05, 7., 31.5];
    w.terrain.set([31, 7, 31], STONE);
    let original = w.ground.items_for_test_mut().clone();
    let mut prev = first(&w, 1).next;
    for seq in 1..=4 {
        let p = w.players.get_mut(&1).unwrap();
        let input = match seq {
            1 => pick(),
            2 => {
                w.terrain.set([31, 7, 31], AIR);
                p.character.inventory.slots.fill(Some(InventoryEntry {
                    item_id: "exa:stone".into(),
                    quantity: 1,
                    instance: None,
                }));
                pick()
            }
            3 => {
                p.character.inventory.slots.fill(None);
                p.character.inventory.revision = i64::MAX as u64;
                pick()
            }
            _ => {
                p.character.inventory.revision = 0;
                PlayerInput {
                    attack: true,
                    ..Default::default()
                }
            }
        };
        w.input(1, seq, input).unwrap();
        step(&mut w);
        let snapshot = receive(&w, &mut rx);
        assert_eq!(snapshot.seq, seq);
        if seq == 2 {
            assert!(
                snapshot.container_error.contains("已满"),
                "Missing full inventory warning"
            );
        }
        assert_eq!(w.ground.items_for_test().clone(), original);
        prev = delta(&w, prev, &[]);
    }
    assert_eq!(w.players[&1].actions.attack_tick, w.tick);
    w.input(1, 5, pick()).unwrap();
    step(&mut w);
    receive(&w, &mut rx);
    delta(&w, prev, &[original[0].id]);
}

#[test]
fn sixteen_players_remove_in_execution_order_then_cross_to_inline_together() {
    let mut w = world(INLINE_LIMIT + MAX_REMOVED + 2);
    let mut peers = Vec::new();
    let mut ids = Vec::new();
    for i in 0..MAX_REMOVED {
        let pos = [28.5 + 3. * (i % 4) as f32, 7., 29.5 + 3. * (i / 4) as f32];
        let id = (MAX_REMOVED - i) as u32;
        peers.push(join(&mut w, id, pos));
        w.ground.items_for_test_mut()[i].position = pos;
        w.ground.items_for_test_mut()[i].id = 5000 + i as u32 * 11;
        ids.push(w.ground.items_for_test_mut()[i].id);
        if id <= 2 {
            w.ground.items_for_test_mut()[MAX_REMOVED + i].position = pos;
        }
        w.input(id, 1, pick()).unwrap();
    }
    assert!(w.register_player(17, mpsc::channel(4).0).is_err());
    let prev = first(&w, 1).next;
    ids.reverse();
    step(&mut w);
    for rx in &mut peers {
        assert_eq!(receive(&w, rx).inventory.len(), 1);
    }
    assert_eq!(w.ground.removed(), ids);
    let prev = delta(&w, prev, &ids);
    assert_eq!(prev.total, 1026);
    for id in [2, 1] {
        w.input(id, 2, pick()).unwrap();
    }
    step(&mut w);
    for rx in &mut peers {
        receive(&w, rx);
    }
    assert_eq!(w.ground.removed().len(), 2);
    assert_eq!(w.ground.items_for_test().clone().len(), INLINE_LIMIT);
    assert_eq!(w.ground_frame(1, Some(prev)).unwrap(), first(&w, 1));
}

#[test]
fn death_remains_and_successor_keep_the_connection_but_relogin_starts_over() {
    let mut w = world(INLINE_LIMIT + 2);
    w.mode = GameMode::Survival;
    let mut rx = login(&mut w, 1, 11);
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.position = FEET;
    let starter = p.character.inventory.slots[0].clone().unwrap();
    let mut friend = login(&mut w, 2, 22);
    w.players.get_mut(&2).unwrap().character.body.position = [31.5, 7., 31.5];
    w.ground.items_for_test_mut()[0].position = FEET;
    step(&mut w);
    receive(&w, &mut rx);
    receive(&w, &mut friend);
    let live = first(&w, 1).next;
    w.input_for_life(1, 1, 1, pick()).unwrap();
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    step(&mut w);
    assert_eq!(receive(&w, &mut rx).hp, 0);
    receive(&w, &mut friend);
    assert!(w.awaiting_successor(1));
    let dead = delta(&w, live, &[]);
    w.input_for_life(2, 1, 1, pick()).unwrap();
    step(&mut w);
    receive(&w, &mut rx);
    let bag = receive(&w, &mut friend).inventory;
    assert!(bag.slots.contains(&Some(starter)));
    let waiting = delta(&w, dead, &[]);
    w.new_character(1, 1);
    assert_eq!(w.players[&1].character.life.generation, 2);
    w.players.get_mut(&1).unwrap().character.body.position = FEET;
    w.input_for_life(1, 1, 2, pick()).unwrap();
    step(&mut w);
    assert_eq!(receive(&w, &mut rx).seq, 0);
    receive(&w, &mut friend);
    let successor = delta(&w, waiting, &[]);
    w.input_for_life(1, 2, 3, pick()).unwrap();
    step(&mut w);
    assert_eq!(receive(&w, &mut rx).seq, 3);
    receive(&w, &mut friend);
    let prev = delta(&w, successor, &[1026]);
    w.unregister_player(1);
    assert_eq!(w.ground_frame(1, None), Err(Error::PlayerId));
    let mut rejoined = login(&mut w, 3, 11);
    step(&mut w);
    receive(&w, &mut rejoined);
    receive(&w, &mut friend);
    assert_eq!(w.ground_frame(3, Some(prev)), Err(Error::Previous));
    assert_eq!(first(&w, 3).next.total, 1025);
}
