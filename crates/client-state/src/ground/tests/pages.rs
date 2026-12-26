use super::*;

#[test]
fn full_baseline_stays_private_until_commit_then_removes_in_place() {
    let items = exa_item_catalog::registry().unwrap();
    let mut source = rows(MAX_ITEMS);
    source[MAX_ITEMS - 1].id = 0;
    source.swap(1, MAX_ITEMS / 2);
    let mut ground = cache();
    let mut count = 0;
    for start in (0..MAX_ITEMS).step_by(PAGE_SIZE) {
        ground.stage(ME, page(&source, start), items).unwrap();
        count += 1;
        hidden(&ground);
    }
    assert_eq!(count, 25);
    assert_eq!(count, MAX_PAGES);
    {
        let _abandoned = ground
            .prepare(ME, TICK, &paged(MAX_ITEMS), vec![], items)
            .unwrap();
    }
    hidden(&ground);
    ground
        .prepare(ME, TICK, &paged(MAX_ITEMS), vec![], items)
        .unwrap()
        .adopt();
    published(&ground, TICK, TICK, &source);
    let allocation = ground.rows().as_ptr();
    let first_key = ground.rows()[0].item_id.as_ptr();

    ground
        .prepare(ME, TICK + 1, &delta(TICK, MAX_ITEMS, &[]), vec![], items)
        .unwrap()
        .adopt();
    published(&ground, TICK + 1, TICK, &source);
    assert_eq!(ground.rows().as_ptr(), allocation);
    assert_eq!(ground.rows()[0].item_id.as_ptr(), first_key);

    let removed = [0, source[MAX_ITEMS / 2].id, u32::MAX];
    let update = delta(TICK + 1, MAX_ITEMS, &removed);
    {
        let _abandoned = ground
            .prepare(ME, TICK + 2, &update, vec![], items)
            .unwrap();
    }
    published(&ground, TICK + 1, TICK, &source);
    ground
        .prepare(ME, TICK + 2, &update, vec![], items)
        .unwrap()
        .adopt();
    source.remove(MAX_ITEMS - 1);
    source.remove(MAX_ITEMS / 2);
    source.remove(0);
    published(&ground, TICK + 2, TICK + 2, &source);
    assert_eq!(ground.rows().as_ptr(), allocation);
    let repeat = delta(TICK + 2, source.len(), &[source[0].id, 0]);
    assert_eq!(
        ground.prepare(ME, TICK + 3, &repeat, vec![], items).err(),
        Some(Error::MissingRemoval(0))
    );
    published(&ground, TICK + 2, TICK + 2, &source);
}

#[test]
fn completed_tool_pages_release_deduplication_state_before_publication() {
    let items = exa_item_catalog::registry().unwrap();
    for n in [LARGE, PAGE_SIZE, 2 * PAGE_SIZE + 1] {
        let mut source = rows(n);
        for (i, row) in source.iter_mut().enumerate() {
            tool(row, (i as u128 + 1).to_le_bytes());
        }
        let mut ground = cache();
        for offset in (0..n).step_by(PAGE_SIZE) {
            ground.stage(ME, page(&source, offset), items).unwrap();
            hidden(&ground);
            if offset + PAGE_SIZE < n {
                let Baseline::Receiving { uuids, .. } = &ground.baseline else {
                    panic!("missing partial baseline");
                };
                assert_eq!(uuids.len(), offset + PAGE_SIZE);
            }
        }
        assert!(matches!(ground.baseline, Baseline::Staged(_)));
        {
            let _discarded = ground.prepare(ME, TICK, &paged(n), vec![], items).unwrap();
        }
        hidden(&ground);
        assert!(!ground.view().contains_id(source[n - 1].id));
        ground
            .prepare(ME, TICK, &paged(n), vec![], items)
            .unwrap()
            .adopt();
        published(&ground, TICK, TICK, &source);
        assert!(ground.view().contains_id(source[n - 1].id));
    }
}

#[test]
fn conflicts_on_last_row_are_global_and_fatal() {
    let items = exa_item_catalog::registry().unwrap();
    let mut source = rows(2 * PAGE_SIZE + 2);
    tool(&mut source[0], [1; 16]);
    for conflict in [ProtocolError::DuplicateId, ProtocolError::DuplicateUuid] {
        let mut ground = cache();
        ground.stage(ME, page(&source, 0), items).unwrap();
        ground.stage(ME, page(&source, PAGE_SIZE), items).unwrap();
        let mut tail = source.pop().unwrap();
        let original = tail.clone();
        if conflict == ProtocolError::DuplicateUuid {
            tool(&mut tail, [1; 16]);
        } else {
            tail.id = source[0].id;
        }
        source.push(tail);
        assert_eq!(
            ground.stage(ME, page(&source, 2 * PAGE_SIZE), items),
            Err(Error::Protocol(conflict))
        );
        *source.last_mut().unwrap() = original;
        assert_eq!(
            ground.stage(ME, page(&source, 2 * PAGE_SIZE), items),
            Err(Error::FailedConnection)
        );
        hidden(&ground);
    }
}

#[test]
fn first_page_checks_recipient_offsets_total_and_registered_tool() {
    let items = exa_item_catalog::registry().unwrap();
    let mut source = rows(PAGE_SIZE + 1);
    let mut wrong = page(&source, 0);
    wrong.state.player_id = OTHER.player_id;
    let mut overflow = page(&source, 0);
    overflow.state.total = MAX_ITEMS + 1;
    for (packet, reason) in [
        (wrong, ProtocolError::PlayerId),
        (overflow, ProtocolError::Total),
        (page(&source, PAGE_SIZE), ProtocolError::Offset),
    ] {
        let mut ground = cache();
        assert_eq!(
            ground.stage(ME, packet, items),
            Err(Error::Protocol(reason))
        );
        assert_eq!(
            ground.stage(ME, page(&source, 0), items),
            Err(Error::FailedConnection)
        );
        hidden(&ground);
    }
    source[0].item_id = CROWBAR.into();
    assert_eq!(
        cache().stage(ME, page(&source, 0), items),
        Err(Error::Protocol(ProtocolError::Instance))
    );
}

#[test]
fn cannot_skip_repeat_or_switch_batches_or_truncate_the_tail() {
    let items = exa_item_catalog::registry().unwrap();
    let source = rows(2 * PAGE_SIZE + 2);
    let mut player = page(&source, PAGE_SIZE);
    player.state.player_id = OTHER.player_id;
    let mut tick = page(&source, PAGE_SIZE);
    tick.state.tick += 1;
    let mut total = page(&source, PAGE_SIZE);
    total.state.total -= 1;
    for (packet, reason) in [
        (page(&source, 0), ProtocolError::Offset),
        (page(&source, 2 * PAGE_SIZE), ProtocolError::Offset),
        (player, ProtocolError::PlayerId),
        (tick, ProtocolError::Tick),
        (total, ProtocolError::Total),
    ] {
        let mut ground = cache();
        ground.stage(ME, page(&source, 0), items).unwrap();
        assert_eq!(
            ground.stage(ME, packet, items),
            Err(Error::Protocol(reason))
        );
        hidden(&ground);
    }
    let mut ground = cache();
    ground.stage(ME, page(&source, 0), items).unwrap();
    ground.stage(ME, page(&source, PAGE_SIZE), items).unwrap();
    let mut short = page(&source[..source.len() - 1], 2 * PAGE_SIZE);
    short.state.total = source.len();
    assert_eq!(
        ground.stage(ME, short, items),
        Err(Error::Protocol(ProtocolError::PageLength))
    );
    hidden(&ground);
}

#[test]
fn incomplete_pages_block_empty_world_and_late_continuation() {
    let items = exa_item_catalog::registry().unwrap();
    let source = rows(PAGE_SIZE + 1);
    for update in [
        GroundUpdate::Inline,
        paged(source.len()),
        delta(TICK - 1, source.len(), &[]),
    ] {
        let mut ground = cache();
        ground.stage(ME, page(&source, 0), items).unwrap();
        assert_eq!(
            ground.prepare(ME, TICK, &update, vec![], items).err(),
            Some(Error::Incomplete {
                received: PAGE_SIZE,
                total: source.len()
            })
        );
        assert_eq!(
            ground.stage(ME, page(&source, PAGE_SIZE), items),
            Err(Error::FailedConnection)
        );
        hidden(&ground);
    }
}

#[test]
fn complete_or_adopted_set_rejects_more_pages() {
    let items = exa_item_catalog::registry().unwrap();
    let source = rows(LARGE);
    let mut ground = cache();
    ground.stage(ME, page(&source, 0), items).unwrap();
    assert_eq!(
        ground.stage(ME, page(&source, 0), items),
        Err(Error::UnexpectedPage)
    );
    hidden(&ground);
    for n in [0, INLINE_LIMIT, LARGE] {
        let mut ground = baseline(&source[..n], items);
        assert_eq!(
            ground.stage(ME, page(&source, 0), items),
            Err(Error::UnexpectedPage)
        );
        published(&ground, TICK, TICK, &source[..n]);
    }
}

#[test]
fn reconnect_never_inherits_pages_or_accepts_old_source_with_reused_id() {
    let items = exa_item_catalog::registry().unwrap();
    let source = rows(PAGE_SIZE + 1);
    {
        let mut old = cache();
        old.stage(ME, page(&source, 0), items).unwrap();
    }
    for (sender, offset, reason) in [
        (ME, 0, Error::WrongConnection),
        (RECONNECT, PAGE_SIZE, Error::Protocol(ProtocolError::Offset)),
    ] {
        let mut fresh = GroundCache::new(RECONNECT).unwrap();
        assert_eq!(
            fresh.stage(sender, page(&source, offset), items),
            Err(reason)
        );
        hidden(&fresh);
    }
    let mut fresh = GroundCache::new(RECONNECT).unwrap();
    fresh.stage(RECONNECT, page(&source, 0), items).unwrap();
    assert_eq!(
        fresh.stage(ME, page(&source, PAGE_SIZE), items),
        Err(Error::WrongConnection)
    );
    hidden(&fresh);
    let mut fresh = GroundCache::new(RECONNECT).unwrap();
    fresh
        .prepare(RECONNECT, 1, &GroundUpdate::Inline, rows(1), items)
        .unwrap()
        .adopt();
    published(&fresh, 1, 1, &rows(1));
}
