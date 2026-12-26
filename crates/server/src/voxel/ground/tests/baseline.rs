use super::*;

#[test]
fn largest_first_frame_preserves_all_rows_and_tools_without_legacy_broadcast() {
    // Exercise only the projection at this scale. The real tick and pickup
    // queue run with smaller baselines in the action tests.
    let mut w = world(MAX_ITEMS);
    let _rx = join(&mut w, 1, FEET);
    w.ground.items_for_test_mut()[0].id = 0;
    w.ground.items_for_test_mut()[MAX_ITEMS - 1].id = u32::MAX;
    for (i, row) in w
        .ground
        .items_for_test_mut()
        .iter_mut()
        .step_by(PAGE_SIZE)
        .enumerate()
    {
        tool(row, i as u8 + 1);
    }
    let frame = first(&w, 1);
    assert_eq!(frame.pages.len(), MAX_PAGES);
    assert_eq!(frame.pages.len(), 25);
    assert_eq!(frame.pages.last().unwrap().rows().len(), 1696);
    w.tick += 1;
    delta(&w, frame.next, &[]);
    let template = w.ground.items_for_test()[1].clone();
    w.ground
        .items_for_test_mut()
        .push(GroundItem3d { id: 1, ..template });
    assert_eq!(w.ground_frame(1, None), Err(Error::Total));
}

#[test]
fn last_page_conflicts_and_catalog_errors_reject_the_whole_candidate() {
    let mut w = world(PAGE_SIZE + 1);
    let _rx = join(&mut w, 1, FEET);
    tool(&mut w.ground.items_for_test_mut()[0], 45);
    let id = w.ground.items_for_test_mut()[PAGE_SIZE].id;
    w.ground.items_for_test_mut()[PAGE_SIZE].id = w.ground.items_for_test_mut()[0].id;
    assert_eq!(w.ground_frame(1, None), Err(Error::DuplicateId));
    w.ground.items_for_test_mut()[PAGE_SIZE].id = id;
    tool(&mut w.ground.items_for_test_mut()[PAGE_SIZE], 45);
    assert_eq!(w.ground_frame(1, None), Err(Error::DuplicateUuid));
    tool(&mut w.ground.items_for_test_mut()[PAGE_SIZE], 46);
    w.ground.items_for_test_mut()[PAGE_SIZE]
        .instance
        .as_mut()
        .unwrap()
        .durability = 61;
    assert_eq!(w.ground_frame(1, None), Err(Error::Instance));
    tool(&mut w.ground.items_for_test_mut()[PAGE_SIZE], 46);
    assert_eq!(first(&w, 1).pages.len(), 2);
    w.ground.items_for_test_mut().truncate(INLINE_LIMIT);
    w.ground.items_for_test_mut()[0].instance = None;
    assert_eq!(w.ground_frame(1, None), Err(Error::Instance));
}

#[test]
fn tail_catalog_error_precedes_earlier_cross_page_conflicts() {
    let mut w = world(PAGE_SIZE + 2);
    let _rx = join(&mut w, 1, FEET);
    let rows = w.ground.items_for_test_mut();
    tool(&mut rows[0], 45);
    tool(&mut rows[PAGE_SIZE], 45);
    let id = rows[PAGE_SIZE].id;
    rows[PAGE_SIZE].id = rows[0].id;
    rows[PAGE_SIZE + 1].item_id = CROWBAR.into();
    assert_eq!(w.ground_frame(1, None), Err(Error::Instance));
    tool(&mut w.ground.items_for_test_mut()[PAGE_SIZE + 1], 46);
    assert_eq!(w.ground_frame(1, None), Err(Error::DuplicateId));
    w.ground.items_for_test_mut()[PAGE_SIZE].id = id;
    assert_eq!(w.ground_frame(1, None), Err(Error::DuplicateUuid));
}

#[test]
fn recipient_tick_and_previous_count_must_match_even_at_the_inline_boundary() {
    let mut w = world(INLINE_LIMIT + 1);
    let mut rx = join(&mut w, 1, FEET);
    w.ground.items_for_test_mut()[1].position = FEET;
    w.tick = 0;
    assert_eq!(w.ground_frame(1, None), Err(Error::Tick));
    w.tick = i64::MAX as u64 + 1;
    assert_eq!(w.ground_frame(1, None), Err(Error::Tick));
    w.tick = 41;
    assert_eq!(w.ground_frame(2, None), Err(Error::PlayerId));
    let start = first(&w, 1).next;
    step(&mut w);
    receive(&w, &mut rx);
    for wrong in [
        GroundState {
            player_id: 2,
            ..start
        },
        GroundState {
            tick: start.tick - 1,
            ..start
        },
        GroundState {
            tick: w.tick,
            ..start
        },
        GroundState {
            total: start.total + 1,
            ..start
        },
    ] {
        assert!(w.ground_frame(1, Some(wrong)).is_err());
    }
    let prev = delta(&w, start, &[]);
    w.input(1, 1, pick()).unwrap();
    step(&mut w);
    receive(&w, &mut rx);
    assert_eq!(w.ground.removed(), [1024]);
    assert_eq!(w.ground.items_for_test().clone().len(), 1024);
    let wrong = GroundState {
        total: 1024,
        ..prev
    };
    assert_eq!(w.ground_frame(1, Some(wrong)), Err(Error::Removals));
    let inline = first(&w, 1);
    assert_eq!(w.ground_frame(1, Some(prev)).unwrap(), inline);
    step(&mut w);
    receive(&w, &mut rx);
    assert_eq!(w.ground_frame(1, Some(inline.next)).unwrap(), first(&w, 1));
    drop(rx);
    assert_eq!(w.ground_frame(1, None), Err(Error::PlayerId));
    assert_eq!(w.ground_frame(1, Some(inline.next)), Err(Error::PlayerId));
}

#[test]
fn bypassing_the_tick_limit_rejects_the_frame_without_truncating_ownership() {
    // Fault injection only. The real input queue cannot execute this many
    // actions from one player in one tick.
    let mut w = world(INLINE_LIMIT + MAX_REMOVED + 2);
    let _rx = join(&mut w, 1, FEET);
    let prev = first(&w, 1).next;
    w.tick += 1;
    let ids: Vec<_> = w
        .ground
        .items_for_test()
        .iter()
        .take(MAX_REMOVED + 1)
        .map(|row| row.id)
        .collect();
    for _ in &ids {
        w.pickup_item(1, 0);
    }
    assert_eq!(w.ground.removed(), ids);
    assert_eq!(w.players[&1].character.inventory.revision, 17);
    assert_eq!(w.ground.items_for_test().clone().len(), INLINE_LIMIT + 1);
    assert_eq!(w.ground_frame(1, Some(prev)), Err(Error::Removals));
    assert_eq!(w.ground_frame(1, None), Err(Error::Removals));
}

#[test]
fn exhausted_tick_retains_last_committed_removal_and_empty_inline() {
    let mut w = world(1);
    let mut rx = join(&mut w, 1, FEET);
    w.tick = i64::MAX as u64 - 1;
    w.ground.items_for_test_mut()[0].position = FEET;
    let base = first(&w, 1).next;
    w.input(1, 1, pick()).unwrap();
    step(&mut w);
    assert!(receive(&w, &mut rx).items.is_empty());
    let empty = first(&w, 1);
    w.tick();
    assert_eq!(w.tick, i64::MAX as u64);
    assert_eq!(w.ground.removed(), [1]);
    assert_eq!(w.ground_frame(1, Some(base)).unwrap(), empty);
    assert!(rx.rx.is_empty());
}

#[test]
fn v29_reload_pages_the_restored_order_without_a_previous_record() {
    let mut w = world(INLINE_LIMIT + 2);
    let mut rx = login(&mut w, 1, 8);
    w.ground.items_for_test_mut()[0].position = w.players[&1].character.body.position;
    tool(&mut w.ground.items_for_test_mut()[1], 99);
    w.input(1, 1, pick()).unwrap();
    step(&mut w);
    receive(&w, &mut rx);
    assert_eq!(w.ground.removed(), [1026]);
    // Source order favors the nearer tool in the lower X column. Restore
    // orders by ID, putting the ordinary item across the seam first.
    w.ground.items_for_test_mut()[0].position = [31.25, 7., 31.5];
    w.ground.items_for_test_mut().last_mut().unwrap().position = [32.5, 7., 31.5];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("world3d.bin");
    w.save(&path).unwrap();
    let data = std::fs::read(&path).unwrap();
    assert_eq!(&data[..8], b"DNG3D001");
    let save: Save = rmp_serde::from_slice(&data[8..]).unwrap();
    assert_eq!(save.version, 29);
    let mut loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(loaded.tick, w.tick);
    assert!(loaded.ground.removed().is_empty());
    // Region restore orders by ID. Never reuse the pre-save Vec order.
    w.ground.items_for_test_mut().sort_by_key(|row| row.id);
    assert_eq!(
        loaded.ground.items_for_test().clone(),
        w.ground.items_for_test().clone()
    );
    let mut peer = login(&mut loaded, 2, 8);
    step(&mut loaded);
    receive(&loaded, &mut peer);
    let frame = first(&loaded, 2);
    assert_eq!(frame.next.total, 1025);
    assert_eq!(
        frame.pages[0].rows().last().unwrap().instance.unwrap().uuid,
        [99; 16]
    );
    loaded.players.get_mut(&2).unwrap().character.body.position = [31.5, 7., 31.5];
    loaded.input(2, 1, pick()).unwrap();
    step(&mut loaded);
    let after = receive(&loaded, &mut peer);
    assert_eq!(loaded.ground.removed(), [1]);
    assert_eq!(after.items.len(), INLINE_LIMIT);
    assert_eq!(after.items.last().unwrap().instance.unwrap().uuid, [99; 16]);
}
