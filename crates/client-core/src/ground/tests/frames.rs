use super::*;

#[test]
fn paged_requires_complete_matching_world_without_inline_rows() {
    let items = catalog();
    let source = rows(LARGE);
    for (sender, tick, update, inline, reason) in [
        (ME, TICK, paged(LARGE + 1), vec![], ProtocolError::Staging),
        (ME, TICK + 1, paged(LARGE), vec![], ProtocolError::Staging),
        (OTHER, TICK, paged(LARGE), vec![], ProtocolError::PlayerId),
        (ME, TICK, paged(LARGE), rows(1), ProtocolError::InlineItems),
        (
            ME,
            TICK,
            GroundUpdate::Inline,
            vec![],
            ProtocolError::Staging,
        ),
        (
            ME,
            TICK,
            delta(TICK - 1, LARGE, &[]),
            vec![],
            ProtocolError::Staging,
        ),
    ] {
        let mut ground = cache();
        ground.stage(ME, page(&source, 0), &items).unwrap();
        assert_eq!(
            ground.prepare(sender, tick, &update, inline, &items).err(),
            Some(Error::Protocol(reason))
        );
        assert_eq!(
            ground
                .prepare(ME, TICK, &paged(LARGE), vec![], &items)
                .err(),
            Some(Error::FailedConnection)
        );
        hidden(&ground);
    }
    assert_eq!(
        cache()
            .prepare(ME, TICK, &paged(LARGE), vec![], &items)
            .err(),
        Some(Error::Protocol(ProtocolError::Staging))
    );
}

#[test]
fn recipient_and_initial_world_are_bound_even_without_pages() {
    let items = catalog();
    for player_id in [0, i32::MAX as u32 + 1] {
        assert!(matches!(
            GroundCache::new(Recipient { player_id, ..ME }),
            Err(Error::Protocol(ProtocolError::PlayerId))
        ));
    }
    for (sender, reason) in [
        (OTHER, Error::Protocol(ProtocolError::PlayerId)),
        (RECONNECT, Error::WrongConnection),
    ] {
        let mut ground = cache();
        assert_eq!(
            ground
                .prepare(sender, TICK, &GroundUpdate::Inline, rows(1), &items)
                .err(),
            Some(reason)
        );
        hidden(&ground);
    }
    let mut ground = cache();
    assert_eq!(
        ground
            .prepare(ME, TICK, &delta(TICK - 1, LARGE, &[]), vec![], &items)
            .err(),
        Some(Error::Protocol(ProtocolError::Previous))
    );
    hidden(&ground);
    let mut ground = cache();
    {
        let _abandoned = ground
            .prepare(ME, TICK, &GroundUpdate::Inline, rows(2), &items)
            .unwrap();
    }
    hidden(&ground);
    ground
        .prepare(ME, TICK, &GroundUpdate::Inline, vec![], &items)
        .unwrap()
        .adopt();
    published(&ground, TICK, TICK, &[]);
    assert_eq!(
        ground
            .prepare(ME, TICK + 1, &GroundUpdate::Inline, rows(1), &items)
            .err(),
        Some(Error::Protocol(ProtocolError::Removals))
    );
    published(&ground, TICK, TICK, &[]);
}

#[test]
fn delta_rejects_mismatched_context_before_any_removal() {
    let items = catalog();
    let n = LARGE + MAX_REMOVED + 1;
    let source = rows(n);
    let id = source[0].id;
    let first = delta(TICK, n, &[id]);
    let too_many: Vec<_> = source.iter().take(MAX_REMOVED + 1).map(|r| r.id).collect();
    for (sender, tick, update, inline, reason) in [
        (
            OTHER,
            TICK + 1,
            first.clone(),
            vec![],
            ProtocolError::PlayerId,
        ),
        (ME, TICK - 1, first.clone(), vec![], ProtocolError::Previous),
        (ME, TICK, first.clone(), vec![], ProtocolError::Previous),
        (ME, TICK + 2, first.clone(), vec![], ProtocolError::Previous),
        (
            ME,
            TICK + 1,
            delta(TICK - 1, n, &[id]),
            vec![],
            ProtocolError::Previous,
        ),
        (
            ME,
            TICK + 1,
            delta(TICK, n - 1, &[id]),
            vec![],
            ProtocolError::Previous,
        ),
        (ME, TICK + 1, first, rows(1), ProtocolError::InlineItems),
        (
            ME,
            TICK + 1,
            delta(TICK, n, &[id, id]),
            vec![],
            ProtocolError::DuplicateId,
        ),
        (
            ME,
            TICK + 1,
            delta(TICK, n, &too_many),
            vec![],
            ProtocolError::Removals,
        ),
        (
            ME,
            TICK + 1,
            GroundUpdate::Inline,
            rows(INLINE_LIMIT),
            ProtocolError::Removals,
        ),
    ] {
        let mut ground = baseline(&source, &items);
        assert_eq!(
            ground.prepare(sender, tick, &update, inline, &items).err(),
            Some(Error::Protocol(reason))
        );
        published(&ground, TICK, TICK, &source);
    }
    let mut ground = baseline(&source, &items);
    let invalid = delta(TICK, n, &[id, source[13].id, 42]);
    assert_eq!(
        ground.prepare(ME, TICK + 1, &invalid, vec![], &items).err(),
        Some(Error::MissingRemoval(42))
    );
    assert_eq!(
        ground
            .prepare(ME, TICK + 1, &delta(TICK, n, &[id]), vec![], &items)
            .err(),
        Some(Error::FailedConnection)
    );
    published(&ground, TICK, TICK, &source);
}

#[test]
fn sixteen_removals_then_inline_and_no_resurrection() {
    let items = catalog();
    let mut source = rows(LARGE + MAX_REMOVED);
    let mut ground = baseline(&source, &items);
    ground
        .prepare(
            ME,
            TICK + 1,
            &delta(TICK, source.len(), &[]),
            vec![],
            &items,
        )
        .unwrap()
        .adopt();
    published(&ground, TICK + 1, TICK, &source);
    let removed: Vec<_> = source.drain(1..=MAX_REMOVED).map(|r| r.id).collect();
    ground
        .prepare(
            ME,
            TICK + 2,
            &delta(TICK + 1, LARGE + MAX_REMOVED, &removed),
            vec![],
            &items,
        )
        .unwrap()
        .adopt();
    published(&ground, TICK + 2, TICK + 2, &source);
    let survivor = source[1..].to_vec();
    {
        let _abandoned = ground
            .prepare(
                ME,
                TICK + 3,
                &GroundUpdate::Inline,
                survivor.clone(),
                &items,
            )
            .unwrap();
    }
    published(&ground, TICK + 2, TICK + 2, &source);
    ground
        .prepare(
            ME,
            TICK + 3,
            &GroundUpdate::Inline,
            survivor.clone(),
            &items,
        )
        .unwrap()
        .adopt();
    published(&ground, TICK + 3, TICK + 3, &survivor);
    ground
        .prepare(
            ME,
            TICK + 4,
            &GroundUpdate::Inline,
            survivor.clone(),
            &items,
        )
        .unwrap()
        .adopt();
    published(&ground, TICK + 4, TICK + 3, &survivor);
    let mut edited = survivor.clone();
    edited[5].id = source[0].id;
    assert_eq!(
        ground
            .prepare(ME, TICK + 5, &GroundUpdate::Inline, edited, &items)
            .err(),
        Some(Error::ChangedRow(source[0].id))
    );
    published(&ground, TICK + 4, TICK + 3, &survivor);
}

#[test]
fn threshold_requires_inline_and_preserves_exact_subsequence() {
    let items = catalog();
    let mut source = rows(INLINE_LIMIT + MAX_REMOVED);
    tool(&mut source[20], [2; 16]);
    let removed: Vec<_> = source.iter().take(MAX_REMOVED).map(|r| r.id).collect();
    let mut ground = baseline(&source, &items);
    assert_eq!(
        ground
            .prepare(
                ME,
                TICK + 1,
                &delta(TICK, source.len(), &removed),
                vec![],
                &items
            )
            .err(),
        Some(Error::Protocol(ProtocolError::Total))
    );
    published(&ground, TICK, TICK, &source);
    let mut next = source.clone();
    next.remove(0);
    next.remove(100);
    next.truncate(INLINE_LIMIT);
    let mut ground = baseline(&source, &items);
    ground
        .prepare(ME, TICK + 1, &GroundUpdate::Inline, next.clone(), &items)
        .unwrap()
        .adopt();
    published(&ground, TICK + 1, TICK + 1, &next);

    for prior in [&source[..], &next[..]] {
        let mutations: [fn(&mut [GroundItem3d]); 7] = [
            |v| v.swap(0, 1),
            |v| v[0].id = 42,
            |v| v[0].position[1] += 1.0,
            |v| v[0].position[0] = -0.0,
            |v| v[0].item_id = exa_protocol::BANDAGE.into(),
            |v| v[19].instance.as_mut().unwrap().uuid = [3; 16],
            |v| v[19].instance.as_mut().unwrap().durability -= 1,
        ];
        for mutate in mutations {
            let mut ground = baseline(prior, &items);
            let mut tampered = next.clone();
            mutate(&mut tampered);
            assert!(matches!(
                ground.prepare(ME, TICK + 1, &GroundUpdate::Inline, tampered, &items),
                Err(Error::ChangedRow(_))
            ));
            published(&ground, TICK, TICK, prior);
        }
    }
}

#[test]
fn inline_validates_catalog_limits_and_removal_to_empty() {
    let items = catalog();
    let mut invalid = rows(1);
    tool(&mut invalid[0], [2; 16]);
    invalid[0].instance.as_mut().unwrap().durability += 1;
    for (inline, reason) in [
        (invalid, ProtocolError::Instance),
        (rows(LARGE), ProtocolError::InlineItems),
    ] {
        let mut ground = cache();
        assert_eq!(
            ground
                .prepare(ME, TICK, &GroundUpdate::Inline, inline, &items)
                .err(),
            Some(Error::Protocol(reason))
        );
        hidden(&ground);
    }
    let mut ground = baseline(&rows(MAX_REMOVED), &items);
    ground
        .prepare(ME, TICK + 1, &GroundUpdate::Inline, vec![], &items)
        .unwrap()
        .adopt();
    published(&ground, TICK + 1, TICK + 1, &[]);
    let source = rows(MAX_REMOVED + 1);
    let mut ground = baseline(&source, &items);
    assert_eq!(
        ground
            .prepare(ME, TICK + 1, &GroundUpdate::Inline, vec![], &items)
            .err(),
        Some(Error::Protocol(ProtocolError::Removals))
    );
    published(&ground, TICK, TICK, &source);
}

#[test]
fn same_connection_survives_validated_death_and_successor_frames() {
    use exa_protocol::{
        community::Scores,
        frontier::{
            frame::FrontierSnapshot, notices::Notices, private::PrivateSnapshot, PublicScene,
        },
        Actor3d, Body, CharacterLife, DeathCause, GameMode, Snapshot3d, SurvivalSnapshot,
        WorldClock,
    };

    let items = catalog();
    let source = rows(LARGE + 1);
    let mut ground = cache();
    ground.stage(ME, page(&source, 0), &items).unwrap();
    let mut clock = WorldClock::default();
    let position = [2., 24., 4.];
    for (tick, generation, dead, update) in [
        (TICK, 7, false, paged(source.len())),
        (TICK + 1, 7, true, delta(TICK, source.len(), &[])),
        (
            TICK + 2,
            8,
            false,
            delta(TICK + 1, source.len(), &[source[0].id]),
        ),
    ] {
        clock.advance_tick();
        let mut world = Snapshot3d {
            seq: 42,
            body: Body {
                position,
                ..Default::default()
            },
            flying: false,
            hp: if dead { 0 } else { 100 },
            actors: if dead {
                vec![]
            } else {
                vec![Actor3d {
                    id: ME.player_id,
                    kind: 0,
                    position,
                    yaw: 0.,
                    hp: 100,
                    max_hp: 100,
                }]
            },
            items: vec![],
            inventory: Default::default(),
            log: vec![],
            container: None,
            container_error: String::new(),
            survival: Some(Box::new(SurvivalSnapshot {
                life: CharacterLife {
                    generation,
                    died_at: dead.then_some(clock),
                },
                death_cause: dead.then_some(DeathCause::Unknown),
                craft: None,
                utility: None,
                needs: Default::default(),
                remains: vec![],
            })),
        };
        let frame = FrontierSnapshot {
            tick,
            clock,
            scene: PublicScene::default(),
            notices: Notices::new(vec![]).unwrap(),
            private: (!dead).then(|| {
                Box::new(PrivateSnapshot {
                    player_id: ME.player_id,
                    generation,
                    elapsed_ticks: clock.elapsed_ticks(),
                    scores: Scores {
                        generation,
                        valley_aid: 0,
                        road_crew: 0,
                    },
                    tracking: Default::default(),
                    selection: None,
                    receipt: None,
                    vehicle_result: None,
                })
            }),
        };
        if generation == 8 {
            // A late failure elsewhere in this frame cannot commit the pickup.
            {
                let _pending = ground
                    .prepare(ME, frame.tick, &update, vec![], &items)
                    .unwrap();
                world.hp = 101;
                assert!(frame
                    .validate_for(GameMode::Survival, ME.player_id, &world, &items)
                    .is_err());
                world.hp = 100;
            }
            published(&ground, TICK + 1, TICK, &source);
        }
        frame
            .validate_for(GameMode::Survival, ME.player_id, &world, &items)
            .unwrap();
        ground
            .prepare(ME, frame.tick, &update, world.items, &items)
            .unwrap()
            .adopt();
        if generation == 7 {
            published(&ground, tick, TICK, &source);
        } else {
            published(&ground, tick, tick, &source[1..]);
        }
    }
}
