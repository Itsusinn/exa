use super::*;

fn equal_tickets() -> (Frame, Dialogue, Request, PageRequest) {
    let mut f = Frame::new();
    f.select(panel(Holder::Posted));
    f.view.tracking = full(REMOTE);
    let mut d = f.start();
    let trade = submit(&mut d, TRADE);
    let next = d.next_page().unwrap();
    let page = turn(&mut d, next);
    assert_eq!((trade.request_id, page.request_id), (1, 1));
    assert_eq!(page.after, f.view.tracking.next_after);
    (f, d, trade, page)
}

fn tail(request: PageRequest) -> TrackingPage {
    TrackingPage {
        request_id: request.request_id,
        after: request.after,
        ..Default::default()
    }
}

#[test]
fn no_cross_unlock_even_with_matching_vehicle_and_live_rows_while_waiting() {
    for page_first in [true, false] {
        let (mut f, mut d, trade, page) = equal_tickets();
        f.view.vehicle_result = Some(VehicleResult {
            request_id: 1,
            id: Some(1),
            revision: Some(2),
            success: true,
            message: "result".into(),
        });
        f.view.tracking = full(REMOTE + 1);
        f.view.tracking.rows[0].position[0] += 0.5;
        assert_eq!(f.apply(&mut d), Effects::default());
        assert_eq!(d.pending_resident(), Some(trade));
        assert_eq!(d.pending_page(), Some(page));
        assert_eq!(
            d.submit_page(d.first_page(), never),
            Err(SubmitError::Pending)
        );
        if page_first {
            f.view.tracking = tail(page);
            assert_eq!(
                f.apply(&mut d),
                Effects {
                    page: Some(page),
                    resident: None
                }
            );
            assert_eq!(d.pending_resident(), Some(trade));
            assert_eq!(d.pending_page(), None);
        } else {
            f.view.receipt = Some(receipt(1, false));
            assert_eq!(
                f.apply(&mut d),
                Effects {
                    resident: Some((trade, receipt(1, false))),
                    page: None
                }
            );
            assert_eq!(d.pending_resident(), None);
            assert_eq!(d.pending_page(), Some(page));
        }
        assert_eq!(f.apply(&mut d), Effects::default());
        f.view.tracking = tail(page);
        f.view.receipt = Some(receipt(1, false));
        let effects = f.apply(&mut d);
        assert_eq!(effects.page, (!page_first).then_some(page));
        assert_eq!(
            effects.resident,
            page_first.then_some((trade, receipt(1, false)))
        );
        assert_eq!(f.apply(&mut d), Effects::default());
        assert_eq!((d.pending_resident(), d.pending_page()), (None, None));
    }
}

#[test]
fn either_bad_half_or_outer_discard_keeps_both_pending_and_the_old_display() {
    let (mut f, mut d, trade, page) = equal_tickets();
    let old_button = d.next_page();
    f.world.inventory.revision += 1;
    f.vehicle(false);
    f.view.receipt = Some(receipt(1, true));
    f.view.tracking = tail(page);
    f.view.tracking.after = None;
    assert_eq!(f.stage(&mut d).err(), Some(FrameError::Page));
    f.view.tracking = tail(page);
    f.view.tracking.request_id += 1;
    assert_eq!(f.stage(&mut d).err(), Some(FrameError::Page));
    f.view.receipt = Some(receipt(2, true));
    assert_eq!(f.stage(&mut d).err(), Some(FrameError::Receipt));
    f.view.tracking = tail(page);
    for bad in [
        Receipt {
            id: REMOTE,
            ..receipt(1, true)
        },
        receipt(2, true),
    ] {
        f.view.receipt = Some(bad);
        assert_eq!(f.stage(&mut d).err(), Some(FrameError::Receipt));
    }
    f.view.receipt = Some(receipt(1, true));
    {
        // For example, an unrelated correction candidate failed.
        let _discarded = f.stage(&mut d).unwrap();
    }
    assert_eq!(d.pending_resident(), Some(trade));
    assert_eq!(d.pending_page(), Some(page));
    assert_eq!(d.display.panel, Some(panel(Holder::Posted)));
    assert_eq!(d.display.inventory_revision, BAG);
    assert_eq!(d.next_page(), old_button);

    assert_eq!(
        f.apply(&mut d),
        Effects {
            resident: Some((trade, receipt(1, true))),
            page: Some(page)
        }
    );
    assert_eq!(d.display.panel, None);
    assert_eq!(d.display.inventory_revision, BAG + 1);
    assert_eq!(d.next_page(), None);
    assert_eq!(f.apply(&mut d), Effects::default());
}

#[test]
fn unchanged_ids_and_receipt_keep_their_storage_while_quotes_refresh() {
    let mut f = Frame::new();
    f.select(panel(Holder::Posted));
    f.view.receipt = Some(receipt(41, false));
    let mut d = f.start();
    let ids = d.residents.as_ptr();
    let message = d.receipt.as_ref().unwrap().message.as_ptr();
    let mut refreshed = panel(Holder::Posted);
    refreshed.key.revision += 1;
    refreshed.key.token += 1;
    f.select(refreshed);
    f.world.inventory.revision += 1;
    for _ in 0..2 {
        let candidate = f.stage(&mut d).unwrap();
        assert!(candidate.changed_residents.is_none());
        assert_eq!(candidate.adopt(), Effects::default());
        assert_eq!(d.residents.as_ptr(), ids);
        assert_eq!(d.receipt.as_ref().unwrap().message.as_ptr(), message);
    }
    assert_eq!(d.submit(click(TRADE), never), Err(SubmitError::Stale));
    let fresh = Action::Trade {
        panel: refreshed.key,
        offer: Trade::Trusted,
        expected_inventory_revision: BAG + 1,
    };
    assert_eq!(submit(&mut d, fresh).request_id, 42);
}

#[test]
fn same_count_resident_replacement_and_late_receipt_publish_together() {
    let mut f = Frame::new();
    let mut d = f.start();
    let request = submit(&mut d, VIEW);
    let mut neighbor = panel(Holder::Posted);
    neighbor.key.id = NPC + 1;
    f.public = Some(neighbor);
    f.view.receipt = Some(receipt(request.request_id, false));
    {
        let _discarded = f.stage(&mut d).unwrap();
    }
    assert_eq!(d.residents, [NPC]);
    assert_eq!(d.pending_resident(), Some(request));
    assert_eq!(d.receipt, None);
    assert_eq!(f.apply(&mut d).resident, Some((request, receipt(1, false))));
    assert_eq!(f.apply(&mut d), Effects::default());
    assert_eq!(d.submit(click(VIEW), never), Err(SubmitError::Unavailable));
    assert_eq!(
        submit(
            &mut d,
            Action::View {
                id: neighbor.key.id
            }
        )
        .request_id,
        2
    );
}

#[test]
fn initial_watermarks_are_silent_and_confirmed_keys_cannot_be_rewritten() {
    let mut f = Frame::new();
    f.view.receipt = Some(receipt(41, false));
    f.view.tracking.request_id = 8;
    f.view.tracking.after = Some(u32::MAX);
    let mut d = f.start();
    assert_eq!(f.apply(&mut d), Effects::default());
    for pending in [false, true] {
        if pending {
            assert_eq!(submit(&mut d, VIEW).request_id, 42);
            let first = d.first_page();
            assert_eq!(turn(&mut d, first).request_id, 9);
        }
        for altered in [
            None,
            Some(receipt(40, false)),
            Some(receipt(43, true)),
            Some(receipt(41, true)),
            Some(Receipt {
                message: "changed".into(),
                ..receipt(41, false)
            }),
            Some(Receipt {
                id: REMOTE,
                ..receipt(41, false)
            }),
        ] {
            f.view.receipt = altered;
            assert_eq!(f.stage(&mut d).err(), Some(FrameError::Receipt));
        }
        f.view.receipt = Some(receipt(41, false));
        let confirmed = f.view.tracking.clone();
        for (id, after) in [(0, None), (7, None), (8, None), (9, Some(0)), (10, None)] {
            // A nonzero total behind the old upper bound cannot be carried
            // into an empty first page. Test valid frames with wrong keys.
            f.view.tracking = TrackingPage {
                request_id: id,
                after,
                ..Default::default()
            };
            assert_eq!(f.stage(&mut d).err(), Some(FrameError::Page));
        }
        f.view.tracking = confirmed;
        f.view.tracking.total += 1;
        assert_eq!(f.apply(&mut d), Effects::default());
        assert_eq!(d.pending_resident().is_some(), pending);
        assert_eq!(d.pending_page().is_some(), pending);
    }
    f.view.receipt = Some(receipt(42, true));
    f.view.tracking = TrackingPage {
        request_id: 9,
        ..Default::default()
    };
    let effects = f.apply(&mut d);
    assert_eq!(effects.resident.unwrap().0.request_id, 42);
    assert_eq!(effects.page.unwrap().after, None);
    assert_eq!(f.apply(&mut d), Effects::default());
}

#[test]
fn use_only_displayed_next_after_and_source_even_on_a_full_last_page() {
    let mut f = Frame::new();
    f.view.tracking = full(REMOTE);
    let mut d = f.start();
    let old = d.next_page().unwrap();
    let old_first = d.first_page();
    f.view.tracking.next_after = None;
    f.view.tracking.total -= 1;
    assert_eq!(f.apply(&mut d), Effects::default());
    assert_eq!(d.next_page(), None);
    assert_eq!(d.submit_page(old, never), Err(SubmitError::Stale));
    f.view.tracking = full(REMOTE + 3);
    assert_eq!(f.apply(&mut d), Effects::default());
    assert_eq!(d.submit_page(old, never), Err(SubmitError::Stale));

    let displayed = d.next_page().unwrap();
    let first = turn(&mut d, old_first);
    assert_eq!(first.after, None);
    f.view.tracking.request_id = first.request_id;
    assert_eq!(f.apply(&mut d).page, Some(first));
    // Destination hasn't changed, but the displayed source has.
    for stale in [displayed, old_first] {
        assert_eq!(d.submit_page(stale, never), Err(SubmitError::Stale));
    }
    let button = d.next_page().unwrap();
    let next = turn(&mut d, button);
    assert_eq!(next.after, f.view.tracking.next_after);
    f.view.tracking = TrackingPage::default();
    assert_eq!(f.stage(&mut d).err(), Some(FrameError::Page));
    f.view.tracking = TrackingPage {
        request_id: 1,
        ..Default::default()
    };
    assert_eq!(f.apply(&mut d), Effects::default());
    // The cursor and all later claims have disappeared. The reply still
    // names the originally issued bound, even on an empty page.
    f.view.tracking = tail(next);
    assert_eq!(f.apply(&mut d).page, Some(next));
    f.view.tracking.rows.push(claim(REMOTE + 100));
    f.view.tracking.total = 1;
    assert_eq!(f.apply(&mut d), Effects::default());
    let reset = d.first_page();
    assert_eq!(turn(&mut d, reset).after, None);
}

#[test]
fn driver_can_page_without_selection_and_receives_earlier_trade_outcome() {
    let (mut f, mut d, trade, page) = equal_tickets();
    f.vehicle(true);
    f.view.receipt = Some(receipt(1, false));
    f.view.tracking = tail(page);
    let effects = f.apply(&mut d);
    assert_eq!(effects.resident, Some((trade, receipt(1, false))));
    assert_eq!(effects.page, Some(page));
    for action in [VIEW, TRADE, DELIVER] {
        assert_eq!(
            d.submit(click(action), never),
            Err(SubmitError::Unavailable)
        );
    }
    let button = d.first_page();
    let first = turn(&mut d, button);
    f.view.tracking = full(REMOTE);
    f.view.tracking.request_id = first.request_id;
    assert_eq!(f.apply(&mut d).page, Some(first));
    let button = d.next_page().unwrap();
    assert_eq!(turn(&mut d, button).after, f.view.tracking.next_after);
}

#[test]
fn queue_failure_keeps_the_number_and_does_not_disturb_the_other_stream() {
    let mut f = Frame::new();
    f.select(panel(Holder::Posted));
    let mut d = f.start();
    let first = d.first_page();
    let mut rejected = None;
    assert_eq!(
        d.submit_page(first, |r| {
            rejected = Some(r);
            Err("full".into())
        }),
        Err(SubmitError::Queue("full".into()))
    );
    assert_eq!(d.pending_page(), None);
    let page = turn(&mut d, first);
    assert_eq!(Some(page), rejected);
    let mut unsent = None;
    assert_eq!(
        d.submit(click(ACCEPT), |r| {
            unsent = Some(r);
            Err("closed".into())
        }),
        Err(SubmitError::Queue("closed".into()))
    );
    assert_eq!(d.pending_resident(), None);
    assert_eq!(d.pending_page(), Some(page));
    assert_eq!(f.apply(&mut d), Effects::default());
    assert_eq!(Some(submit(&mut d, ACCEPT)), unsent);
    assert_eq!(d.submit_page(first, never), Err(SubmitError::Pending));
    assert_eq!(d.pending_page(), Some(page));
}

#[test]
fn final_signed_tickets_work_once_and_exhaust_separately() {
    let mut f = Frame::new();
    f.view.receipt = Some(receipt(MAX_REQUEST - 1, true));
    f.view.tracking.request_id = MAX_REQUEST - 2;
    let mut d = f.start();
    let last = submit(&mut d, VIEW);
    assert_eq!(last.request_id, MAX_REQUEST);
    f.view.receipt = Some(receipt(MAX_REQUEST, false));
    assert_eq!(f.apply(&mut d).resident.unwrap().0, last);
    assert_eq!(d.submit(click(VIEW), never), Err(SubmitError::Exhausted));
    for id in [MAX_REQUEST - 1, MAX_REQUEST] {
        let first = d.first_page();
        let request = turn(&mut d, first);
        assert_eq!(request.request_id, id);
        f.view.tracking.request_id = id;
        assert_eq!(f.apply(&mut d).page, Some(request));
    }
    assert_eq!(
        d.submit_page(d.first_page(), never),
        Err(SubmitError::Exhausted)
    );
    assert_eq!(f.apply(&mut d), Effects::default());
    assert_eq!((d.pending_resident(), d.pending_page()), (None, None));
}

#[test]
fn reject_other_lives_then_reinitialize_only_at_the_connection_boundary() {
    let (_, mut old, trade, page) = equal_tickets();
    let old_first = old.first_page();
    let mut other = Frame::new();
    other.world.actors[0].id += 1;
    other.view.player_id += 1;
    assert_eq!(other.stage(&mut old).err(), Some(FrameError::Recipient));
    other.view.receipt = Some(Receipt {
        player_id: other.view.player_id,
        ..receipt(2, true)
    });
    other.view.tracking.request_id = 2;
    assert_eq!(other.stage(&mut old).err(), Some(FrameError::Recipient));

    let mut successor = Frame::new();
    successor.view.generation += 1;
    successor.view.scores.generation += 1;
    let owner = successor.world.survival.as_mut().unwrap();
    owner.life.generation += 1;
    owner.craft.as_mut().unwrap().progression = Progression::new(LIFE + 1).unwrap();
    assert_eq!(successor.stage(&mut old).err(), Some(FrameError::Recipient));
    assert_eq!(old.pending_resident(), Some(trade));
    assert_eq!(old.pending_page(), Some(page));

    let mut f = Frame::new();
    let scene = f.checked();
    f.world.hp = 0;
    assert_eq!(
        Dialogue::new(&f.world, &scene, &f.view).err(),
        Some(FrameError::Recipient)
    );
    f.world.survival = None;
    assert_eq!(
        Dialogue::new(&f.world, &scene, &f.view).err(),
        Some(FrameError::Recipient)
    );
    drop(old);
    let mut next = successor.start();
    assert_eq!(next.submit(click(VIEW), never), Err(SubmitError::Stale));
    assert_eq!(next.submit_page(old_first, never), Err(SubmitError::Stale));
    let c = Interaction {
        generation: LIFE + 1,
        ..click(VIEW)
    };
    assert_eq!(next.submit(c, |_| Ok(())).unwrap().request_id, 1);
    let mut reconnect = Frame::new().start();
    assert_eq!(
        (reconnect.pending_resident(), reconnect.pending_page()),
        (None, None)
    );
    assert_eq!(
        reconnect.submit(click(TRADE), never),
        Err(SubmitError::Stale)
    );
    assert_eq!(submit(&mut reconnect, VIEW).request_id, 1);
    let first = reconnect.first_page();
    assert_eq!(turn(&mut reconnect, first).request_id, 1);
}
