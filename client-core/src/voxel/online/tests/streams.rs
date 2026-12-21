use super::*;

fn next_vehicle(c: &Client3d) -> Option<u64> {
    c.online().unwrap().transfer().unwrap().next_request_id()
}

#[test]
fn preview_peek_and_submit_share_the_number_through_failure_wait_and_confirmation() {
    use crate::frontier::preview::Target;
    let mut c = client(Survival);
    let row = VehicleSnapshot {
        anchor: [5.5, 4., 6.],
        ..car(7, None)
    };
    let first = Packet::new(60, 0).cars(vec![row]);
    let _ = first.clone().adopt(&mut c);
    let state = c.online().unwrap();
    let preview = state
        .scene()
        .unwrap()
        .preview(&c.terrain, c.body.position, 0., -0.25)
        .unwrap();
    assert_eq!(next_vehicle(&c), Some(1));
    assert_eq!(
        preview.target(
            state.private().unwrap().generation,
            next_vehicle(&c).unwrap()
        ),
        Some(Target::Vehicle(row.target))
    );
    let inspect = VehicleClick {
        rotation: [0., -0.25],
        ..vehicle(VehicleAction::Inspect { id: CAR })
    };
    assert_eq!(
        c.request_vehicle(SOURCE, inspect, |r| {
            assert_eq!(r.request_id, 1);
            Err("full".into())
        }),
        Err(SubmitError::Vehicle(transfer::SubmitError::Transport(
            "full".into()
        )))
    );
    assert_eq!(next_vehicle(&c), Some(1));
    let sent = c.request_vehicle(SOURCE, inspect, |_| Ok(())).unwrap();
    assert_eq!(sent.request_id, 1);
    assert_eq!(next_vehicle(&c), None);
    let mut waiting = first;
    waiting.frontier.tick += 1;
    assert_eq!(
        waiting.clone().adopt(&mut c).vehicle,
        transfer::Effect::Waiting
    );
    assert_eq!(next_vehicle(&c), None);
    assert_eq!(
        c.request_vehicle(SOURCE, inspect, never),
        Err(SubmitError::Vehicle(transfer::SubmitError::Busy))
    );
    waiting.frontier.tick += 1;
    waiting.view().vehicle_result = Some(receipt(sent.request_id, Some(row.target.revision)));
    assert_eq!(waiting.adopt(&mut c).vehicle, transfer::Effect::Completed);
    assert_eq!(next_vehicle(&c), Some(2));
    assert_eq!(
        c.request_vehicle(SOURCE, inspect, |_| Ok(()))
            .unwrap()
            .request_id,
        2
    );
}

#[test]
fn last_vehicle_ticket_changes_from_busy_to_exhausted_only_on_adoption() {
    let mut c = client(Survival);
    let max = i64::MAX as u64;
    let mut initial = Packet::new(10, 0);
    initial.view().vehicle_result = Some(receipt(max - 1, None));
    let _ = initial.adopt(&mut c);
    let inspect = vehicle(VehicleAction::Inspect { id: CAR });
    assert_eq!(next_vehicle(&c), Some(max));
    let sent = c.request_vehicle(SOURCE, inspect, |_| Ok(())).unwrap();
    assert_eq!(sent.request_id, max);
    assert_eq!(next_vehicle(&c), None);
    assert_eq!(
        c.request_vehicle(SOURCE, inspect, never),
        Err(SubmitError::Vehicle(transfer::SubmitError::Busy))
    );
    let mut rejected = Packet::new(11, 0);
    rejected.view().vehicle_result = Some(receipt(max, None));
    assert_eq!(rejected.adopt(&mut c).vehicle, transfer::Effect::Rejected);
    assert_eq!(next_vehicle(&c), None);
    assert_eq!(
        c.request_vehicle(SOURCE, inspect, never),
        Err(SubmitError::Vehicle(transfer::SubmitError::Exhausted))
    );
}

fn click() -> dialogue::Interaction {
    dialogue::Interaction {
        player_id: ME,
        generation: LIFE,
        action: Action::View { id: NPC },
        yaw: VIEW[0],
        pitch: VIEW[1],
    }
}

fn resident_receipt(request_id: u64) -> Receipt {
    Receipt {
        player_id: ME,
        generation: LIFE,
        request_id,
        id: NPC,
        success: true,
        message: "resident".into(),
    }
}

fn panel(holder: Holder) -> Panel {
    Panel {
        key: PanelKey {
            id: NPC,
            token: 21,
            revision: 2,
        },
        faction: 1,
        scores: Scores {
            generation: LIFE,
            valley_aid: 0,
            road_crew: 0,
        },
        stock: Supplies {
            planks: 0,
            berries: 0,
            drinks: 0,
            rations: 0,
            bandages: 8,
            scrap: 0,
        },
        created_at: 0,
        tick: 0,
        serial: 1,
        phase: Phase::Active {
            opened_at: 0,
            quantity: 2,
            holder,
        },
    }
}

fn community(tick: u64, seq: u32) -> Packet {
    let mut p = Packet::new(tick, seq);
    let resident = Resident {
        id: NPC,
        faction: 1,
        position: [5.5, 4., 8.],
        yaw: 0.,
        greeting: false,
    };
    let (ledger, _) = panel(Holder::Posted).preview_at(0).unwrap();
    p.frontier.scene = PublicScene::new(vec![], vec![resident]).unwrap();
    p.frontier.notices = Notices::new(vec![Notice::from_ledger(NPC, ledger).unwrap()]).unwrap();
    p
}

fn full_page() -> TrackingPage {
    // Only distant claims may be omitted from the public scene.
    let rows: Vec<_> = (100..100 + TRACKING_PAGE_SIZE as u32)
        .map(|i| {
            let (ledger, me) = panel(Holder::Mine { accepted_at: 0 })
                .preview_at(0)
                .unwrap();
            Tracking::from_ledger(NPC + i, [2., 26., 16. * i as f32 + 2.], ledger, me.owner)
                .unwrap()
        })
        .collect();
    TrackingPage {
        total: rows.len() as u32 + 1,
        next_after: Some(rows.last().unwrap().id),
        rows,
        ..Default::default()
    }
}

#[test]
fn stale_vehicle_keys_and_generation_are_never_rebound_on_send() {
    let mut c = client(Survival);
    let _ = Packet::new(1, 0).selected().adopt(&mut c);
    let stale = car(6, None).target;
    let operate = |target, inventory_revision| {
        vehicle(VehicleAction::Operate {
            target,
            inventory_revision,
            operation: exa_protocol::vehicle::VehicleOperation::RecoverFrame,
        })
    };
    for intent in [
        vehicle(VehicleAction::Board { target: stale }),
        operate(stale, 0),
        operate(car(7, None).target, 1),
        VehicleClick {
            generation: LIFE - 1,
            ..board()
        },
    ] {
        assert!(c.request_vehicle(SOURCE, intent, never).is_err());
        assert!(c.online().unwrap().transfer().unwrap().pending().is_none());
    }
    let request = c.request_vehicle(SOURCE, board(), |_| Ok(())).unwrap();
    assert_eq!(request.request_id, 1);
    assert_eq!(request.action, board().action);
    assert_eq!([request.yaw, request.pitch], VIEW);
}

#[test]
fn missing_nearby_claim_rejects_the_whole_private_page() {
    let mut c = client(Survival);
    let _ = community(4, 0).adopt(&mut c);
    let mut bad = community(5, 0);
    let (ledger, me) = panel(Holder::Mine { accepted_at: 0 })
        .preview_at(0)
        .unwrap();
    let near = Tracking::from_ledger(NPC + 1, [2., 4., 18.], ledger, me.owner).unwrap();
    bad.view().tracking = TrackingPage {
        rows: vec![near],
        total: 1,
        ..Default::default()
    };
    assert!(matches!(
        bad.deliver(&mut c),
        Err(Error::Frontier(frame::Error::Notices(_)))
    ));
    assert_eq!(c.online().unwrap().private().unwrap().tracking.total, 0);
    assert_eq!(c.online().unwrap().ground_state().unwrap().tick, 4);
}

#[test]
fn three_outstanding_requests_are_correlated_independently_and_notify_once() {
    let mut c = client(Survival);
    let mut first = community(100, 0);
    first.view().tracking = full_page();
    first.view().tracking.request_id = 6;
    first.view().receipt = Some(resident_receipt(20));
    first.view().vehicle_result = Some(receipt(3, None));
    let initial = first.adopt(&mut c);
    assert_eq!(initial.dialogue, dialogue::Effects::default());
    assert_eq!(initial.vehicle, transfer::Effect::Unchanged);
    let state = c.online().unwrap();
    assert!(state.notices().unwrap().get(NPC).is_some());
    let streams = state.dialogue().unwrap();
    let next = streams.next_page().unwrap();
    let old = streams.first_page();
    assert!(c
        .request_resident(SOURCE, click(), |_| Err("full".into()))
        .is_err());
    assert!(c
        .request_page(SOURCE, next, |_| Err("full".into()))
        .is_err());
    let (tx, rx) = sync_channel(1);
    let r = c
        .request_resident(SOURCE, click(), |r| {
            tx.try_send(r).map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(rx.try_recv().unwrap(), r);
    let page = c.request_page(SOURCE, next, |_| Ok(())).unwrap();
    let v = c
        .request_vehicle(SOURCE, vehicle(VehicleAction::Inspect { id: CAR }), |_| {
            Ok(())
        })
        .unwrap();
    assert_eq!((r.request_id, page.request_id, v.request_id), (21, 7, 4));
    assert!(c.request_resident(SOURCE, click(), never).is_err());
    assert!(c.request_page(SOURCE, old, never).is_err());
    c.input(forward(), |_| Ok(())).unwrap();
    let mut done = community(101, 0);
    done.view().selection = Some(Selection::Resident(panel(Holder::Posted)));
    done.view().vehicle_result = Some(receipt(4, None));
    done.view().receipt = Some(resident_receipt(21));
    done.view().tracking = TrackingPage {
        request_id: 7,
        after: page.after,
        ..Default::default()
    };
    let effects = done.clone().adopt(&mut c);
    assert_eq!(effects.dialogue.resident, Some((r, resident_receipt(21))));
    assert_eq!(effects.dialogue.page, Some(page));
    assert_eq!(effects.vehicle, transfer::Effect::Rejected);
    assert_eq!(c.pending.len(), 1);
    assert!(matches!(
        c.online().unwrap().private().unwrap().selection,
        Some(Selection::Resident(_))
    ));
    assert!(c.request_page(SOURCE, old, never).is_err());
    done.frontier.tick += 1;
    let repeated = done.adopt(&mut c);
    assert_eq!(repeated.dialogue, dialogue::Effects::default());
    assert_eq!(repeated.vehicle, transfer::Effect::Unchanged);
}

#[test]
fn late_ground_failure_preserves_every_adopted_stream_and_pending_input() {
    let mut c = client(Survival);
    let mut initial = community(80, 0);
    initial.world.items = ground_rows(2);
    let _ = initial.adopt(&mut c);
    for _ in 0..10 {
        c.input(forward(), |_| Ok(())).unwrap();
    }
    assert!((c.body.position[2] - 8. - 2. * exa_simulation::RADIUS).abs() < 0.006);
    let turn = c.online().unwrap().dialogue().unwrap().first_page();
    let page = c.request_page(SOURCE, turn, |_| Ok(())).unwrap();
    let r = c.request_resident(SOURCE, click(), |_| Ok(())).unwrap();
    let v = c
        .request_vehicle(SOURCE, vehicle(VehicleAction::Inspect { id: CAR }), |_| {
            Ok(())
        })
        .unwrap();
    let pose = (c.body, c.authoritative_body());
    let pending = c.pending.clone();
    let actors = c.actors.clone();
    let state = c.online().unwrap();
    let private = state.private().unwrap().clone();
    let rows = state.scene().unwrap().rows().clone();
    let notices = state.notices().unwrap().clone();
    let mut bad = Packet::new(81, 5).selected();
    bad.view().vehicle_result = Some(receipt(1, Some(7)));
    bad.view().receipt = Some(resident_receipt(1));
    bad.view().tracking.request_id = 1;
    bad.world.inventory.revision = 10;
    bad.world.body.position[0] += 1.;
    bad.world.actors[0].position = bad.world.body.position;
    bad.world.items = ground_rows(1);
    bad.world.items[0].position[0] += 1.;
    assert_eq!(
        bad.deliver(&mut c),
        Err(Error::Ground(ground::Error::ChangedRow(1)))
    );
    assert_eq!(pose, (c.body, c.authoritative_body()));
    assert_eq!(c.last_ack(), 0);
    assert_eq!(c.pending, pending);
    assert_eq!(c.actors, actors);
    assert_eq!(c.inventory.revision, 0);
    assert_eq!(c.ground_items(), ground_rows(2).as_slice());
    assert!(c.items.is_empty());
    let state = c.online().unwrap();
    assert!(state.failed());
    assert_eq!(state.ground_state().unwrap().tick, 80);
    assert_eq!(state.ground_changed_at(), Some(80));
    assert_eq!(state.private(), Some(&private));
    assert_eq!(state.scene().unwrap().rows(), &rows);
    assert_eq!(state.notices(), Some(&notices));
    assert_eq!(state.dialogue().unwrap().pending_resident(), Some(r));
    assert_eq!(state.dialogue().unwrap().pending_page(), Some(page));
    assert_eq!(state.transfer().unwrap().pending(), Some(&v));
}

#[test]
fn wrong_page_cursor_after_valid_vehicle_candidate_does_not_adopt_either() {
    let mut c = client(Survival);
    let _ = Packet::new(7, 0).selected().adopt(&mut c);
    let turn = c.online().unwrap().dialogue().unwrap().first_page();
    let page = c.request_page(SOURCE, turn, |_| Ok(())).unwrap();
    let request = c.request_vehicle(SOURCE, board(), |_| Ok(())).unwrap();
    let mut bad = Packet::new(8, 0).cars(vec![car(8, Some(ME))]);
    bad.view().vehicle_result = Some(receipt(1, Some(8)));
    bad.view().tracking = TrackingPage {
        request_id: 1,
        after: Some(NPC),
        ..Default::default()
    };
    assert_eq!(
        bad.deliver(&mut c),
        Err(Error::Dialogue(dialogue::FrameError::Page))
    );
    let state = c.online().unwrap();
    assert_eq!(state.dialogue().unwrap().pending_page(), Some(page));
    assert_eq!(state.transfer().unwrap().pending(), Some(&request));
    assert!(state.prediction().is_none());
}

#[test]
fn reconnect_same_life_resets_bindings_and_silently_seeds_watermarks() {
    let mut c = client(Survival);
    let mut old = community(40, 0);
    old.world.items = ground_rows(2);
    let _ = old.adopt(&mut c);
    let turn = c.online().unwrap().dialogue().unwrap().first_page();
    c.request_resident(SOURCE, click(), |_| Ok(())).unwrap();
    c.input(forward(), |_| Ok(())).unwrap();
    let new = SOURCE + 1;
    login(&mut c, new, Survival);
    assert!(!c.ready && c.ground_items().is_empty() && c.pending.is_empty());
    assert!(c.online().unwrap().private().is_none());
    load(&mut c, new);
    let mut p = community(40, 0);
    p.view().receipt = Some(resident_receipt(1));
    p.view().vehicle_result = Some(receipt(4, None));
    let e = c.receive_world(new, p.world, p.frontier, p.update).unwrap();
    assert_eq!(e.dialogue, dialogue::Effects::default());
    assert_eq!(e.vehicle, transfer::Effect::Unchanged);
    assert_eq!(next_vehicle(&c), Some(5));
    assert_eq!(c.request_page(SOURCE, turn, never), Err(SubmitError::Stale));
    assert_eq!(
        c.request_resident(SOURCE, click(), never),
        Err(SubmitError::Stale)
    );
    assert_eq!(
        c.request_vehicle(SOURCE, board(), never),
        Err(SubmitError::Stale)
    );
    assert_eq!(
        c.request_resident(new, click(), |_| Ok(()))
            .unwrap()
            .request_id,
        2
    );
    assert_eq!(
        c.request_vehicle(new, vehicle(VehicleAction::Inspect { id: CAR }), |_| Ok(()))
            .unwrap()
            .request_id,
        5
    );
    assert_eq!(c.next_seq, 1);
}
