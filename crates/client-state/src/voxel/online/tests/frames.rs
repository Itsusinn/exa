use super::*;

#[test]
fn legacy_ground_slice_and_new_session_have_disjoint_storage() {
    let mut c = Client3d::default();
    let mut legacy = Packet::new(1, 0).sandbox();
    legacy.world.items = ground_rows(3);
    c.apply_legacy_snapshot(legacy.world);
    assert!(c.online().is_none());
    assert_eq!(c.ground_items().len(), 3);
    assert_eq!(c.ground_items().as_ptr(), c.items.as_ptr());
    assert!(c.ground_view().contains_id(3));
    assert!(c.ground_view().at_cell([2, 4, 6]));
    login(&mut c, SOURCE, Sandbox);
    assert!(c.items.is_empty() && c.ground_items().is_empty());
    assert!(!c.ground_view().contains_id(3));
    assert!(!c.ground_view().at_cell([2, 4, 6]));
    let mut next = Packet::new(3, 0).sandbox();
    next.world.items = ground_rows(1);
    next.frontier.clock.advance_tick();
    let clock = next.frontier.clock;
    c.receive_aux(
        SOURCE,
        ServerMessage::ClockSync {
            mode: Sandbox,
            clock,
        },
    )
    .unwrap();
    assert_eq!(c.calendar, Some((Sandbox, WorldClock::default())));
    assert!(next.adopt(&mut c).ground_changed);
    assert_eq!(c.calendar, Some((Sandbox, clock)));
    assert!(c.items.is_empty());
    assert_eq!(c.ground_items().len(), 1);
}

#[test]
fn welcome_requires_own_catalog_mode_and_source_even_when_player_id_repeats() {
    let mut c = Client3d::default();
    assert_eq!(Packet::new(1, 0).deliver(&mut c), Err(Error::NoWelcome));
    c.begin_online(SOURCE, ME, VIEW).unwrap();
    assert_eq!(Packet::new(1, 0).deliver(&mut c), Err(Error::Login));
    assert_eq!(
        c.receive_aux(
            SOURCE,
            ServerMessage::ItemCatalog(exa_item_catalog::registry().unwrap().clone())
        ),
        Err(Error::Failed)
    );
    login(&mut c, SOURCE + 1, Sandbox);
    assert!(c.item_registry.is_some());
    let p = Packet::new(1, 0);
    assert_eq!(
        c.receive_world(SOURCE + 1, p.world, p.frontier, p.update),
        Err(Error::Survival)
    );
    login(&mut c, SOURCE + 2, Survival);
    assert_eq!(
        c.begin_online(SOURCE + 1, ME, VIEW),
        Err(Error::WrongSource)
    );
    assert_eq!(Packet::new(1, 0).deliver(&mut c), Err(Error::WrongSource));
    assert_eq!(
        c.receive_aux(SOURCE, chunk([0, 0, 0])),
        Err(Error::WrongSource)
    );
    c.apply(chunk([0, 0, 0]));
    assert!(c.terrain.blocks.is_empty());
    let page = GroundPage::from_slice(ME, 1, &ground_rows(INLINE_LIMIT + 1), 0).unwrap();
    assert_eq!(c.receive_ground_page(SOURCE, page), Err(Error::WrongSource));
    assert!(!c.online().unwrap().failed());
    let p = Packet::new(1, 0);
    let _ = c
        .receive_world(SOURCE + 2, p.world, p.frontier, p.update)
        .unwrap();
    assert_eq!(c.phase(), WorldPhase::Loading);
    assert!(c.input(forward(), never).is_err());
}

#[test]
fn only_one_item_catalog_can_follow_the_first_clock_and_sync_keeps_its_floor() {
    let items = || ServerMessage::ItemCatalog(exa_item_catalog::registry().unwrap().clone());
    let mut c = Client3d::default();
    c.begin_online(SOURCE, ME, VIEW).unwrap();
    assert_eq!(c.receive_aux(SOURCE, items()), Err(Error::Login));
    assert!(c.item_registry.is_none());
    login(&mut c, SOURCE + 1, Sandbox);
    assert_eq!(c.receive_aux(SOURCE + 1, items()), Err(Error::Login));
    assert!(c.online().unwrap().failed());

    let mut c = Client3d::default();
    c.begin_online(SOURCE, ME, VIEW).unwrap();
    let mut clock = WorldClock::default();
    for _ in 0..2 {
        c.receive_aux(
            SOURCE,
            ServerMessage::ClockSync {
                mode: Sandbox,
                clock,
            },
        )
        .unwrap();
        clock.advance_tick();
    }
    c.receive_aux(SOURCE, items()).unwrap();
    assert_eq!(c.calendar, Some((Sandbox, WorldClock::default())));
    assert_eq!(
        Packet::new(2, 0).sandbox().deliver(&mut c),
        Err(Error::Clock)
    );
    assert_eq!(c.online().unwrap().tick(), None);
}

#[test]
fn retired_source_cannot_confirm_identical_board_or_input_after_reconnect() {
    let mut c = client(Survival);
    let first = Packet::new(40, 0).selected();
    let _ = first.clone().adopt(&mut c);
    c.input(forward(), |_| Ok(())).unwrap();
    let old = c.request_vehicle(SOURCE, board(), |_| Ok(())).unwrap();

    let current = SOURCE + 1;
    login(&mut c, current, Survival);
    load(&mut c, current);
    let _ = c
        .receive_world(current, first.world, first.frontier, first.update)
        .unwrap();
    for _ in 0..2 {
        c.input(forward(), |_| Ok(())).unwrap();
    }
    assert_eq!(
        c.request_vehicle(current, board(), |_| Ok(())).unwrap(),
        old
    );
    let predicted = c.body;
    let pending = c.pending.clone();
    let mut success = Packet::new(41, 1).cars(vec![car(8, Some(ME))]);
    success.view().vehicle_result = Some(receipt(old.request_id, Some(8)));
    assert_eq!(success.clone().deliver(&mut c), Err(Error::WrongSource));
    let state = c.online().unwrap();
    assert!(!state.failed());
    assert_eq!(state.tick(), Some(40));
    assert_eq!(state.transfer().unwrap().pending(), Some(&old));
    assert!(state.prediction().is_none());
    assert_eq!(c.body, predicted);
    assert_eq!(c.pending, pending);
    assert_eq!((c.last_ack(), c.next_seq), (0, 3));

    let effects = c
        .receive_world(current, success.world, success.frontier, success.update)
        .unwrap();
    assert_eq!(effects.vehicle, transfer::Effect::Boarded(CAR));
    assert!(effects.reset_interpolation && c.pending.is_empty());
    assert_eq!((c.last_ack(), c.next_seq), (1, 3));
}

#[test]
fn bad_ground_on_death_cannot_clear_the_old_driver_or_execute_pending_inputs() {
    let mut c = client(Survival);
    let mut first = Packet::new(20, 0).cars(vec![car(7, Some(ME))]);
    first.world.items = ground_rows(1);
    let _ = first.adopt(&mut c);
    for _ in 0..3 {
        c.input(forward(), |_| Ok(())).unwrap();
    }
    let mut corrected = Packet::new(21, 1).cars(vec![car(8, Some(ME))]);
    corrected.world.items = ground_rows(1);
    let _ = corrected.adopt(&mut c);
    let leave_request = c.request_vehicle(SOURCE, leave(), |_| Ok(())).unwrap();
    let previous = c.online().unwrap().prediction().unwrap().sample();
    let pending = c.pending.clone();
    let mut death = Packet::new(22, 2);
    death.world.hp = 0;
    death.world.actors.clear();
    death.frontier.private = None;
    let owner = death.world.survival.as_mut().unwrap();
    owner.life.died_at = Some(WorldClock::default());
    owner.death_cause = Some(DeathCause::Combat);
    death.world.items = ground_rows(1);
    death.world.items[0].id = 2;
    assert_eq!(
        death.deliver(&mut c),
        Err(Error::Ground(ground::Error::ChangedRow(2)))
    );
    let state = c.online().unwrap();
    assert!(state.failed());
    assert_eq!(state.tick(), Some(21));
    assert_eq!(state.transfer().unwrap().pending(), Some(&leave_request));
    assert_eq!(state.prediction().unwrap().sample(), previous);
    assert_eq!(c.body, previous.body);
    assert_eq!(c.spawn_rotation, VIEW);
    assert_eq!(c.hp, 100);
    assert!(!c.dead());
    assert_eq!((c.last_ack(), c.next_seq), (1, 4));
    assert_eq!(c.pending, pending);
    assert_eq!(c.ground_items(), ground_rows(1).as_slice());
    assert!(c.input(forward(), never).is_err());
}

#[test]
fn no_skips_duplicate_tick_wrong_owner_or_mutated_life() {
    for case in 0..9 {
        let mut c = client(Survival);
        let _ = Packet::new(41, 0).adopt(&mut c);
        c.input(forward(), |_| Ok(())).unwrap();
        let body = c.body;
        let mut next = Packet::new(42, 1);
        match case {
            0 => next.frontier.tick = 41,
            1 => next.frontier.tick = 43,
            2 => next.view().player_id = 2,
            3 => next.world.survival.as_mut().unwrap().life.generation += 1,
            4 => next.frontier.private = None,
            5 => next.world.actors[0].position[1] += 1.,
            6 => next.world.body.velocity[0] = f32::NAN,
            7 => next.world.inventory.slots.clear(),
            _ => next.view().generation += 1,
        }
        assert!(next.deliver(&mut c).is_err());
        assert_eq!(c.body, body);
        assert_eq!((c.last_ack(), c.pending.len()), (0, 1));
        assert_eq!(c.online().unwrap().ground_state().unwrap().tick, 41);
        assert_eq!(Packet::new(42, 1).deliver(&mut c), Err(Error::Failed));
        assert!(c.input(forward(), never).is_err());
    }
}

#[test]
fn frame_checks_precede_scene_limits_and_occupancy_without_confirming_input() {
    let mut oversized = Packet::new(2, 1);
    oversized
        .world
        .actors
        .resize(10_017, actor(2, [8., 4., 9.]));
    let mut missing = oversized.clone();
    missing.frontier.scene = PublicScene::new(vec![car(7, Some(3))], vec![]).unwrap();

    let mut unordered = Packet::new(2, 1);
    unordered.world.actors.insert(0, actor(2, [8., 4., 9.]));
    let mut bad_page = unordered.clone();
    bad_page.view().tracking.total = 1;

    let mut distant = Packet::new(2, 1);
    let mut parked = car(7, None);
    parked.anchor[0] = 150.;
    distant.frontier.scene = PublicScene::new(vec![parked], vec![]).unwrap();

    for (next, expected) in [
        (
            missing,
            Error::Frontier(frame::Error::Scene(
                exa_protocol::frontier::Error::MissingDriverActor,
            )),
        ),
        (oversized, Error::Scene(frontier::Error::Capacity)),
        (
            bad_page,
            Error::Frontier(frame::Error::Private(
                exa_protocol::frontier::private::Error::Page,
            )),
        ),
        (unordered, Error::Scene(frontier::Error::ActorOrder)),
        (distant, Error::Scene(frontier::Error::DistantVehicle(CAR))),
    ] {
        let mut c = client(Survival);
        let _ = Packet::new(1, 0).adopt(&mut c);
        c.input(forward(), |_| Ok(())).unwrap();
        let body = c.body;
        assert_eq!(next.deliver(&mut c), Err(expected));
        assert_eq!((c.last_ack(), c.pending.len()), (0, 1));
        assert_eq!(c.online().unwrap().tick(), Some(1));
        assert_eq!(c.body, body);
        assert!(c
            .online()
            .unwrap()
            .scene()
            .unwrap()
            .rows()
            .vehicles()
            .is_empty());
    }
}

#[test]
fn last_protocol_tick_is_adopted_but_its_successor_is_out_of_range() {
    let mut c = client(Sandbox);
    let last = i64::MAX as u64;
    let _ = Packet::new(last - 1, 0).sandbox().adopt(&mut c);
    let _ = Packet::new(last, 0).sandbox().adopt(&mut c);
    c.input(forward(), |_| Ok(())).unwrap();
    let body = c.body;
    assert_eq!(
        Packet::new(last + 1, 1).sandbox().deliver(&mut c),
        Err(Error::Frontier(frame::Error::Tick))
    );
    assert_eq!(c.online().unwrap().tick(), Some(last));
    assert_eq!((c.last_ack(), c.pending.len()), (0, 1));
    assert_eq!(c.body, body);
}

#[test]
fn order_errors_precede_clock_body_and_protocol_errors() {
    for (tick, seq) in [(u64::MAX, 1), (11, 0)] {
        let mut c = client(Sandbox);
        let _ = Packet::new(10, 1).sandbox().adopt(&mut c);
        let mut next = Packet::new(tick, seq).sandbox();
        next.world.body.velocity[0] = f32::NAN;
        let mut floor = WorldClock::default();
        floor.advance_tick();
        c.receive_aux(
            SOURCE,
            ServerMessage::ClockSync {
                mode: Sandbox,
                clock: floor,
            },
        )
        .unwrap();
        assert_eq!(next.deliver(&mut c), Err(Error::Order));
        assert_eq!(c.online().unwrap().tick(), Some(10));
        assert_eq!(c.last_ack(), 1);
    }
}

#[test]
fn calendar_cannot_rewind_exceed_tick_or_publish_a_sync_early() {
    for case in 0..4 {
        let mut c = client(Sandbox);
        let mut first = Packet::new(4, 0).sandbox();
        first.frontier.clock.advance_tick();
        let _ = first.adopt(&mut c);
        let old = c.calendar;
        let mut next = Packet::new(5, 0).sandbox();
        match case {
            0 => {}
            1 => {
                for _ in 0..6 {
                    next.frontier.clock.advance_tick();
                }
            }
            2 => {
                let mut clock = old.unwrap().1;
                clock.advance_tick();
                c.receive_aux(
                    SOURCE,
                    ServerMessage::ClockSync {
                        mode: Sandbox,
                        clock,
                    },
                )
                .unwrap();
                next.frontier.clock = old.unwrap().1;
            }
            _ => next.frontier.tick = 0,
        }
        assert!(next.deliver(&mut c).is_err());
        assert_eq!(c.calendar, old);
    }
    let mut c = client(Sandbox);
    assert_eq!(
        Packet::new(0, 0).sandbox().deliver(&mut c),
        Err(Error::Order)
    );
}

#[test]
fn paged_rows_are_private_until_adoption_and_delta_survives_death_and_successor() {
    let mut c = client(Survival);
    let total = INLINE_LIMIT + 3;
    let rows = ground_rows(total);
    let page = GroundPage::from_slice(ME, 100, &rows, 0).unwrap();
    c.receive_ground_page(SOURCE, page).unwrap();
    assert!(c.ground_items().is_empty());
    assert!(c.online().unwrap().ground_state().is_none());
    let mut initial = Packet::new(100, 0).cars(vec![car(7, Some(ME))]);
    initial.update = GroundUpdate::Paged { total };
    assert!(initial.adopt(&mut c).ground_changed);
    assert_eq!(c.ground_items(), rows.as_slice());
    assert!(c.items.is_empty());
    let storage = c.ground_items().as_ptr();
    c.input(forward(), |_| Ok(())).unwrap();
    c.request_vehicle(SOURCE, leave(), |_| Ok(())).unwrap();
    let turn = c.online().unwrap().dialogue().unwrap().first_page();
    c.request_page(SOURCE, turn, |_| Ok(())).unwrap();
    let mut death = Packet::new(101, 0);
    death.update = GroundUpdate::Delta {
        base_tick: 100,
        before: total,
        removed: vec![1],
    };
    death.world.hp = 0;
    death.world.actors.clear();
    death.frontier.private = None;
    let owner = death.world.survival.as_mut().unwrap();
    owner.life.died_at = Some(WorldClock::default());
    owner.death_cause = Some(DeathCause::Combat);
    let effect = death.adopt(&mut c);
    assert!(effect.ground_changed && effect.life_changed && effect.reset_interpolation);
    assert_eq!(c.phase(), WorldPhase::AwaitSuccessor);
    assert!(c.pending.is_empty());
    assert_eq!(c.ground_items(), &rows[1..]);
    let state = c.online().unwrap();
    assert!(state.private().is_none() && state.transfer().is_none() && state.dialogue().is_none());
    assert!(state.prediction().is_none());
    assert!(c.request_page(SOURCE, turn, never).is_err());
    let mut next = Packet::new(102, 0);
    next.update = GroundUpdate::Delta {
        base_tick: 101,
        before: total - 1,
        removed: vec![],
    };
    next.world.survival.as_mut().unwrap().life.generation += 1;
    next.view().generation += 1;
    next.view().scores.generation += 1;
    let effect = next.clone().adopt(&mut c);
    assert!(effect.life_changed && !effect.ground_changed);
    assert_eq!(c.ground_items().as_ptr(), storage);
    assert_eq!(c.online().unwrap().ground_changed_at(), Some(101));
    assert_eq!(c.spawn_rotation, [0., -0.1]);
    assert!(c.request_page(SOURCE, turn, never).is_err());
    assert_eq!(
        c.request_vehicle(SOURCE, vehicle(VehicleAction::Close), never),
        Err(SubmitError::Stale)
    );
    c.input(forward(), |m| {
        assert!(
            matches!(m, ClientMessage::Input3d { seq: 2, generation, .. } if generation == LIFE + 1)
        );
        Ok(())
    })
    .unwrap();
    assert_eq!((c.last_ack(), c.next_seq), (0, 3));
    assert_eq!(c.pending.front().unwrap().0, 2);
    assert_eq!(
        c.online().unwrap().transfer().unwrap().next_request_id(),
        Some(1)
    );
    // Input 1 died with the previous life. Only execution of 2 advances seq.
    next.frontier.tick = 103;
    next.world.seq = 2;
    next.update = GroundUpdate::Delta {
        base_tick: 102,
        before: total - 1,
        removed: vec![],
    };
    let effect = next.adopt(&mut c);
    assert!(!effect.life_changed && !effect.reset_interpolation);
    assert_eq!((c.last_ack(), c.next_seq), (2, 3));
    assert!(c.pending.is_empty());
    assert_eq!(c.ground_items().as_ptr(), storage);
}

#[test]
fn complete_pages_with_a_mismatched_first_frame_publish_neither_life_nor_streams() {
    let mut c = client(Survival);
    let rows = ground_rows(INLINE_LIMIT + 1);
    let page = GroundPage::from_slice(ME, 40, &rows, 0).unwrap();
    c.receive_ground_page(SOURCE, page).unwrap();
    let calendar = c.calendar;
    let body = c.authoritative_body();
    let mut first = Packet::new(41, 6).cars(vec![car(7, Some(ME))]);
    first.frontier.clock.advance_tick();
    first.view().elapsed_ticks = first.frontier.clock.elapsed_ticks();
    first.view().vehicle_result = Some(receipt(3, None));
    first.world.inventory.revision = 5;
    first.update = GroundUpdate::Paged { total: rows.len() };
    assert_eq!(
        first.deliver(&mut c),
        Err(Error::Ground(ground::Error::Protocol(
            exa_protocol::frontier::ground::Error::Staging
        )))
    );
    let state = c.online().unwrap();
    assert!(state.failed());
    assert!(state.scene().is_none() && state.prediction().is_none());
    assert!(state.private().is_none() && state.transfer().is_none() && state.dialogue().is_none());
    assert!(state.ground_state().is_none() && state.ground_changed_at().is_none());
    assert!(c.ground_items().is_empty() && c.survival.is_none() && !c.ready);
    assert_eq!(c.calendar, calendar);
    assert_eq!(c.authoritative_body(), body);
    assert_eq!((c.last_ack(), c.inventory.revision), (0, 0));
}

#[test]
fn incomplete_page_and_unexpected_page_fail_closed_including_aux_and_requests() {
    let mut c = client(Survival);
    let total = exa_protocol::frontier::ground::PAGE_SIZE + 1;
    let page = GroundPage::from_slice(ME, 1, &ground_rows(total), 0).unwrap();
    c.receive_ground_page(SOURCE, page.clone()).unwrap();
    let mut first = Packet::new(1, 0);
    first.update = GroundUpdate::Paged { total };
    assert!(matches!(
        first.deliver(&mut c),
        Err(Error::Ground(ground::Error::Incomplete { .. }))
    ));
    assert!(c.ground_items().is_empty());
    assert_eq!(
        c.receive_ground_page(SOURCE, page.clone()),
        Err(Error::Failed)
    );
    let mut c = client(Survival);
    let _ = Packet::new(1, 0).selected().adopt(&mut c);
    assert_eq!(
        c.receive_ground_page(SOURCE, page),
        Err(Error::Ground(ground::Error::UnexpectedPage))
    );
    assert_eq!(c.receive_aux(SOURCE, chunk([0, 0, 0])), Err(Error::Failed));
    assert!(c.request_vehicle(SOURCE, board(), never).is_err());
    assert_eq!(Packet::new(2, 0).deliver(&mut c), Err(Error::Failed));
}

#[test]
fn boarding_cannot_reset_input_until_both_streams_and_ground_are_valid() {
    for (echo, page, error) in [
        (
            2,
            1,
            Error::Vehicle(transfer::FrameError::UnexpectedRequest(2)),
        ),
        (1, 1, Error::Dialogue(dialogue::FrameError::Page)),
        (1, 0, Error::Ground(ground::Error::ChangedRow(1))),
    ] {
        let mut c = client(Survival);
        let mut first = Packet::new(30, 0).selected();
        first.world.items = ground_rows(1);
        let _ = first.adopt(&mut c);
        for _ in 0..2 {
            c.input(forward(), |_| Ok(())).unwrap();
        }
        let request = c.request_vehicle(SOURCE, board(), |_| Ok(())).unwrap();
        let pending = c.pending.clone();
        let body = c.body;
        let mut bad = Packet::new(31, 1).cars(vec![car(8, Some(ME))]);
        bad.view().vehicle_result = Some(receipt(echo, Some(8)));
        bad.view().tracking.request_id = page;
        bad.world.items = ground_rows(1);
        bad.world.items[0].position[0] += 1.;
        assert_eq!(bad.deliver(&mut c), Err(error));
        let state = c.online().unwrap();
        assert_eq!(state.tick(), Some(30));
        assert_eq!(state.transfer().unwrap().pending(), Some(&request));
        assert!(state.prediction().is_none());
        assert!(state.private().unwrap().vehicle_result.is_none());
        assert_eq!(c.last_ack(), 0);
        assert_eq!(c.pending, pending);
        assert_eq!(c.body, body);
    }
}

#[test]
fn wrong_board_echo_or_bad_seat_never_authorizes_a_switch() {
    for case in 0..4 {
        let mut c = client(Survival);
        let _ = Packet::new(10, 0).selected().adopt(&mut c);
        c.input(forward(), |_| Ok(())).unwrap();
        let request = c.request_vehicle(SOURCE, board(), |_| Ok(())).unwrap();
        let mut next = Packet::new(11, 1).cars(vec![car(8, Some(ME))]);
        next.view().vehicle_result = Some(receipt(1, Some(8)));
        match case {
            0 => next.view().vehicle_result = None,
            1 => next.view().vehicle_result = Some(receipt(2, Some(8))),
            2 => next.world.body.grounded = true,
            _ => next.world.actors[0].yaw = 0.5,
        }
        let body = c.body;
        assert!(next.deliver(&mut c).is_err());
        assert_eq!(c.body, body);
        assert_eq!((c.last_ack(), c.pending.len()), (0, 1));
        assert_eq!(
            c.online().unwrap().transfer().unwrap().pending(),
            Some(&request)
        );
        assert!(c.online().unwrap().prediction().is_none());
    }
}

fn message(packet: Packet) -> ServerMessage {
    ServerMessage::World3d(Box::new(exa_protocol::frontier::world::WorldFrame {
        snapshot: packet.world,
        frontier: packet.frontier,
        ground: packet.update,
    }))
}

#[test]
fn online_dispatch_publishes_only_the_complete_world_from_this_connection() {
    let mut c = Client3d::default();
    c.begin_online(SOURCE, ME, VIEW).unwrap();
    let sync = ServerMessage::ClockSync {
        mode: Sandbox,
        clock: WorldClock::default(),
    };
    for aux in [
        sync,
        ServerMessage::ItemCatalog(exa_item_catalog::registry().unwrap().clone()),
        chunk([0; 3]),
    ] {
        assert_eq!(c.receive_online(SOURCE, aux), Ok(None));
    }
    let rows = ground_rows(INLINE_LIMIT + 1);
    let page = ServerMessage::GroundPage(GroundPage::from_slice(ME, 47, &rows, 0).unwrap());
    let mut packet = Packet::new(47, 3).sandbox();
    packet.update = GroundUpdate::Paged { total: rows.len() };
    let frame = message(packet);
    assert_eq!(
        c.receive_online(SOURCE - 1, page.clone()),
        Err(Error::WrongSource)
    );
    assert_eq!(c.receive_online(SOURCE, page), Ok(None));
    assert_eq!(
        c.receive_online(SOURCE - 1, frame.clone()),
        Err(Error::WrongSource)
    );
    c.apply(frame.clone());
    c.apply_legacy_snapshot(Packet::new(48, 9).sandbox().world);
    assert!(c.ground_items().is_empty());
    assert_eq!(c.online().unwrap().tick(), None);
    assert!(!c.ready);
    assert_eq!(c.last_ack(), 0);

    let effect = c.receive_online(SOURCE, frame).unwrap().unwrap();
    assert!(effect.ground_changed);
    assert_eq!(c.online().unwrap().tick(), Some(47));
    assert_eq!(c.last_ack(), 3);
    assert_eq!(c.ground_items(), rows);
    c.apply_legacy_snapshot(Packet::new(48, 10).sandbox().world);
    assert_eq!(c.last_ack(), 3);
    assert_eq!(c.ground_items(), rows);
}

#[test]
fn neither_an_untagged_world_nor_an_auxiliary_message_can_skip_ground_checks() {
    let mut c = Client3d::default();
    let msg = message(Packet::new(1, 0).sandbox());
    c.apply(msg.clone());
    assert!(!c.ready && c.online().is_none());
    assert_eq!(c.receive_online(SOURCE, msg.clone()), Err(Error::NoWelcome));
    let rows = ground_rows(INLINE_LIMIT + 1);
    let page = ServerMessage::GroundPage(GroundPage::from_slice(ME, 2, &rows, 0).unwrap());
    for invalid in [page, msg] {
        let mut c = client(Sandbox);
        let _ = Packet::new(1, 0).sandbox().adopt(&mut c);
        assert_eq!(c.receive_aux(SOURCE, invalid), Err(Error::Login));
        assert!(c.online().unwrap().failed());
        let next = message(Packet::new(2, 0).sandbox());
        assert_eq!(c.receive_online(SOURCE, next), Err(Error::Failed));
        assert_eq!(c.online().unwrap().tick(), Some(1));
        assert!(c.ground_items().is_empty());
    }
}

#[test]
fn crafting_requires_login_items_but_missing_or_invalid_recipes_only_hide_the_view() {
    use exa_protocol::{CraftView, Progression, RecipeCatalog};

    let first = || {
        let mut packet = Packet::new(10, 3);
        packet.world.survival.as_mut().unwrap().craft = Some(CraftView {
            progression: Progression::new(LIFE).unwrap(),
            request_id: 0,
            active: None,
            result: None,
        });
        packet
    };
    let mut offline = Client3d::default();
    offline.apply_legacy_snapshot(first().world);
    assert!(offline.survival.is_none());
    offline.calendar = Some((Survival, WorldClock::default()));
    offline.apply_legacy_snapshot(first().world);
    assert!(offline.survival.is_none());
    assert_eq!(offline.last_ack(), 0);

    let invalid = || {
        ServerMessage::RecipeCatalog(RecipeCatalog {
            definitions: vec![],
            practice: vec![],
        })
    };
    for damaged in [false, true] {
        let mut c = Client3d::default();
        login(&mut c, SOURCE, Survival);
        if damaged {
            c.receive_aux(SOURCE, invalid()).unwrap();
        }
        let _ = first().adopt(&mut c);
        assert_eq!(c.last_ack(), 3);
        assert_eq!(c.survival.as_ref().unwrap().life.generation, LIFE);
        assert!(c.craft_view().is_none() && c.recipe_table().is_err());
        assert_eq!(c.receive_aux(SOURCE, invalid()), Err(Error::Login));
        assert_eq!(c.online().unwrap().tick(), Some(10));
    }
}
