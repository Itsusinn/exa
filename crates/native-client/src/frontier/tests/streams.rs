use super::*;
use exa_protocol::frontier::private::TRACKING_PAGE_SIZE;

fn page(quote: Quote, start: u32) -> TrackingPage {
    let (ledger, me) = quote.preview_at(0).unwrap();
    let rows: Vec<_> = (start..start + TRACKING_PAGE_SIZE as u32)
        .map(|i| {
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
fn quote_and_page_have_independent_frozen_actions_and_three_real_model_echoes() {
    let mut s = Scene::new();
    let mut ui = Frontier::default();
    let mine = s.resident(Holder::Mine { accepted_at: 0 });
    let mut quote = s.resident(Holder::Posted);
    s.private().selection = Some(Selection::Resident(quote));
    s.private().tracking = page(mine, 100);
    let _ = s.publish();
    let panel = ui.panel(&s.frame()).unwrap();
    assert_eq!(panel.tracking.rows.len(), 16);
    assert!(panel.summary.contains("480秒"), "Wrong action duration");
    let next = find(&panel, |a| matches!(a, Action::Next(_)));
    let trade = find(&panel, |a| {
        matches!(a, Action::Resident(ResidentAction::Trade { .. }))
    });
    let accept = find(&panel, |a| {
        matches!(a, Action::Resident(ResidentAction::Accept { .. }))
    });
    quote.key.token += 1;
    s.private().selection = Some(Selection::Resident(quote));
    let _ = s.publish();
    stale(&mut ui, &s, trade);
    stale(&mut ui, &s, accept);
    let panel = ui.panel(&s.frame()).unwrap();
    assert_eq!(next, find(&panel, |a| matches!(a, Action::Next(_))));
    s.private().tracking = page(mine, 101);
    let _ = s.publish();
    stale(&mut ui, &s, next);
    let panel = ui.panel(&s.frame()).unwrap();
    let next = find(&panel, |a| matches!(a, Action::Next(_)));
    let close = find(&panel, |a| {
        matches!(a, Action::Resident(ResidentAction::Close { .. }))
    });
    let Some((_, Command::Page(SOURCE, turn))) = ui.resolve(&s.frame(), next).unwrap() else {
        panic!()
    };
    let page = s.world.request_page(SOURCE, turn, |_| Ok(())).unwrap();
    assert_eq!(page.after, panel.tracking.next_after);
    stale(&mut ui, &s, next);
    let Some((_, Command::Resident(SOURCE, click))) = ui.resolve(&s.frame(), close).unwrap() else {
        panic!()
    };
    assert_eq!(click.action, ResidentAction::Close { panel: quote.key });
    let resident = s.world.request_resident(SOURCE, click, |_| Ok(())).unwrap();
    let car = s
        .world
        .request_vehicle(
            SOURCE,
            VehicleClick {
                player_id: 1,
                generation: 1,
                action: Car::Inspect { id: 10 },
                rotation: s.rotation,
            },
            |_| Ok(()),
        )
        .unwrap();
    ui.close();
    ui.update(&s.frame(), FrontierEvents::default());
    let waiting = ui.feedback();
    assert_eq!(waiting.vehicle, Status::Waiting(1));
    assert_eq!(waiting.resident, Status::Waiting(1));
    assert_eq!(waiting.page, Status::Waiting(1));

    let view = s.private();
    view.selection = None;
    view.tracking = TrackingPage {
        request_id: page.request_id,
        after: page.after,
        ..Default::default()
    };
    view.receipt = Some(Receipt {
        player_id: 1,
        generation: 1,
        request_id: resident.request_id,
        id: NPC,
        success: true,
        message: "对话已结束".into(),
    });
    let rejected = VehicleResult {
        request_id: car.request_id,
        success: false,
        id: Some(10),
        revision: None,
        message: "车辆已离开".into(),
    };
    view.vehicle_result = Some(rejected.clone());
    let adopted = s.publish();
    assert_eq!(adopted.vehicle, VehicleEffect::Rejected);
    let later = s.publish();
    assert_eq!(later.vehicle, VehicleEffect::Unchanged);
    assert_eq!(later.dialogue, Default::default());
    ui.update(
        &s.frame(),
        FrontierEvents {
            vehicle: Some((car, rejected, adopted.vehicle)),
            resident: adopted.dialogue.resident,
            page: adopted.dialogue.page,
        },
    );
    ui.update(&s.frame(), FrontierEvents::default());
    assert!(ui.panel(&s.frame()).unwrap().pages.is_empty());
    assert!(matches!(ui.feedback().vehicle, Status::Rejected(1, _)));
    assert!(matches!(ui.feedback().resident, Status::Completed(1, _)));
    let events = ui.take_events();
    assert_eq!(events.vehicle.unwrap().0, car);
    assert_eq!(events.resident.unwrap().0, resident);
    assert_eq!(events.page, Some(page));
    assert_eq!(ui.take_events(), FrontierEvents::default());
    let reopened = ui.panel(&s.frame()).unwrap();
    assert_eq!(reopened.pages.len(), 1);
    assert_eq!(reopened.subject, Subject::Aim(Target::Resident(NPC)));
    let talk = reopened.actions[0].ticket;
    assert_eq!(
        talk.action,
        Action::Resident(ResidentAction::View { id: NPC })
    );
    let mut successor = Scene::new();
    successor.scope = s.scope;
    successor.private().generation = 2;
    successor.private().scores.generation = 2;
    successor.resident(Holder::Posted);
    let _ = successor.publish();
    stale(&mut ui, &successor, talk);
    assert_eq!(ui.feedback().vehicle, Status::Idle);
}

#[test]
fn transient_page_cursor_change_expires_both_page_buttons_but_preserves_vehicle() {
    let mut s = Scene::new();
    let mut ui = Frontier::default();
    let mine = Scene::new().resident(Holder::Mine { accepted_at: 0 });
    s.private().tracking = page(mine, 100);
    s.garage(car());
    let panel = ui.panel(&s.frame()).unwrap();
    let close = find(&panel, |a| a == Action::Vehicle(Car::Close));
    let first = find(&panel, |a| matches!(a, Action::First(_)));
    let next = find(&panel, |a| matches!(a, Action::Next(_)));
    for start in [101, 100] {
        s.private().tracking = page(mine, start);
        let _ = s.publish();
        ui.update(&s.frame(), FrontierEvents::default());
    }
    stale(&mut ui, &s, first);
    stale(&mut ui, &s, next);
    let fresh = ui.panel(&s.frame()).unwrap();
    assert_ne!(first, find(&fresh, |a| a == first.action));
    assert_ne!(next, find(&fresh, |a| a == next.action));
    assert_eq!(close, find(&fresh, |a| a == close.action));
    assert!(matches!(
        ui.resolve(&s.frame(), close),
        Ok(Some((_, Command::Vehicle(SOURCE, _))))
    ));
}

#[test]
fn transient_cargo_change_expires_even_unchanged_actions_but_preserves_page() {
    let mut s = Scene::new();
    let mut ui = Frontier::default();
    s.garage(car());
    open(&mut ui, &s, Tab::Cargo);
    open(&mut ui, &s, Tab::Slot(0));
    let set_quantity = |s: &mut Scene, quantity| {
        let Some(Selection::Vehicle(cargo)) = &mut s.private().selection else {
            panic!()
        };
        cargo.slots.as_mut().unwrap()[0] = Some(InventoryEntry {
            quantity,
            ..stack("exa:stone")
        });
        let _ = s.publish();
    };
    set_quantity(&mut s, 3);
    let panel = ui.panel(&s.frame()).unwrap();
    let first = find(&panel, |a| matches!(a, Action::First(_)));
    let single = find(&panel, |a| {
        matches!(
            a,
            Action::Vehicle(Car::Operate {
                operation: Op::Withdraw { quantity: 1, .. },
                ..
            })
        )
    });
    // Only the trailing "withdraw all" choice disappears. The target and revision stay fixed.
    for quantity in [1, 3] {
        set_quantity(&mut s, quantity);
        ui.update(&s.frame(), FrontierEvents::default());
    }
    stale(&mut ui, &s, single);
    let fresh = ui.panel(&s.frame()).unwrap();
    assert_ne!(single, find(&fresh, |a| a == single.action));
    assert_eq!(first, find(&fresh, |a| a == first.action));
    assert!(matches!(
        ui.resolve(&s.frame(), first),
        Ok(Some((_, Command::Page(SOURCE, _))))
    ));
}

#[test]
fn board_wait_suppresses_input_and_actions_until_real_rejection() {
    let mut s = Scene::new();
    s.garage(car());
    let mut ui = Frontier::default();
    let panel = ui.panel(&s.frame()).unwrap();
    let close = find(&panel, |a| a == Action::Vehicle(Car::Close));
    ui.close();
    stale(&mut ui, &s, close);
    let panel = ui.panel(&s.frame()).unwrap();
    let board = find(&panel, |a| matches!(a, Action::Vehicle(Car::Board { .. })));
    let first = find(&panel, |a| matches!(a, Action::First(_)));
    let Some((_, Command::Vehicle(SOURCE, click))) = ui.resolve(&s.frame(), board).unwrap() else {
        panic!()
    };
    assert!(
        s.world
            .request_vehicle(SOURCE, click, |_| Err("队列已满".into()))
            .is_err(),
        "Full queue accepted a vehicle request"
    );
    assert!(!s.frame().seat_pending);
    ui.update(&s.frame(), FrontierEvents::default());
    stale(&mut ui, &s, board);
    let retry = ui.panel(&s.frame()).unwrap();
    assert_eq!(first, find(&retry, |a| a == first.action));
    let fresh = find(&retry, |a| a == board.action);
    assert_ne!(board, fresh);
    let Some((_, Command::Vehicle(SOURCE, click))) = ui.resolve(&s.frame(), fresh).unwrap() else {
        panic!()
    };
    let req = s.world.request_vehicle(SOURCE, click, |_| Ok(())).unwrap();
    assert_eq!(s.publish().vehicle, VehicleEffect::Waiting);
    assert!(s.frame().seat_pending);
    let pending = ui.panel(&s.frame()).unwrap();
    assert!(pending.actions.is_empty() && pending.pages.is_empty());
    let reply = VehicleResult {
        request_id: req.request_id,
        success: false,
        id: Some(10),
        revision: None,
        message: "座位已占用".into(),
    };
    s.private().vehicle_result = Some(reply.clone());
    let effect = s.publish().vehicle;
    assert_eq!(effect, VehicleEffect::Rejected);
    ui.update(
        &s.frame(),
        FrontierEvents {
            vehicle: Some((req, reply, effect)),
            ..Default::default()
        },
    );
    assert!(!s.frame().seat_pending);
    let unread = ui.panel(&s.frame()).unwrap();
    assert!(unread.actions.is_empty());
    assert_ne!(first, find(&unread, |a| a == first.action));
    assert_eq!(ui.take_events().vehicle.unwrap().0, req);
    assert!(!ui.panel(&s.frame()).unwrap().actions.is_empty());
    stale(&mut ui, &s, board);
    stale(&mut ui, &s, fresh);
    stale(&mut ui, &s, first);
}

#[test]
fn only_my_claim_can_be_delivered_and_inventory_is_pinned() {
    let mut s = Scene::new();
    let mut ui = Frontier::default();
    let other = s.resident(Holder::Other { accepted_at: 0 });
    s.private().selection = Some(Selection::Resident(other));
    let _ = s.publish();
    let deliver = |a| matches!(a, Action::Resident(ResidentAction::Deliver { .. }));
    assert!(!ui
        .panel(&s.frame())
        .unwrap()
        .actions
        .iter()
        .any(|b| deliver(b.action())));
    let mine = s.resident(Holder::Mine { accepted_at: 0 });
    let (ledger, me) = mine.preview_at(0).unwrap();
    s.private().tracking = TrackingPage {
        total: 1,
        rows: vec![Tracking::from_ledger(NPC, [5.5, 4., 8.], ledger, me.owner).unwrap()],
        ..Default::default()
    };
    s.private().selection = Some(Selection::Resident(mine));
    let _ = s.publish();
    let old = find(&ui.panel(&s.frame()).unwrap(), deliver);
    s.world.inventory.revision += 1;
    stale(&mut ui, &s, old);
}
