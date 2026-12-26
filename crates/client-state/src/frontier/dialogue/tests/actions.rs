use super::*;

#[test]
fn settled_or_expired_claim_leaves_a_live_page_and_a_non_actionable_cooldown() {
    for delivered in [true, false] {
        let mut f = Frame::new();
        let mine = panel(Holder::Mine { accepted_at: 0 });
        f.select(mine);
        let mut d = f.start();
        let delivery = submit(&mut d, DELIVER);
        let first = d.first_page();
        let page = turn(&mut d, first);
        let (ledger, actor) = mine.preview_at(0).unwrap();
        let (after, standing) = if delivered {
            let (deal, standing) = ledger.preview_delivery(0, 1, actor).unwrap();
            f.world.inventory.revision += 1;
            (deal.after, standing)
        } else {
            let deadline = f.view.tracking.rows[0].deadline;
            f.view.elapsed_ticks = deadline;
            let update = ledger.advance(deadline, Some(actor)).unwrap();
            (update.after, update.default.unwrap())
        };
        let cooldown = Panel::from_ledger(
            PanelKey {
                token: KEY.token + 1,
                revision: 4,
                ..KEY
            },
            after,
            standing,
        )
        .unwrap();
        assert!(matches!(cooldown.phase, Phase::Waiting { .. }));
        f.select(cooldown);
        f.view.tracking = TrackingPage::default();
        f.view.receipt = Some(receipt(1, delivered));
        assert_eq!(
            f.apply(&mut d),
            Effects {
                resident: Some((delivery, receipt(1, delivered))),
                page: None,
            }
        );
        assert_eq!(d.pending_page(), Some(page));
        for action in [
            Action::Accept {
                panel: cooldown.key,
                serial: cooldown.serial,
            },
            Action::Deliver {
                panel: cooldown.key,
                serial: cooldown.serial,
                expected_inventory_revision: f.world.inventory.revision,
            },
        ] {
            assert_eq!(d.submit(click(action), never), Err(SubmitError::Stale));
        }
        f.view.tracking.request_id = page.request_id;
        assert_eq!(
            f.apply(&mut d),
            Effects {
                resident: None,
                page: Some(page)
            }
        );
    }
}

#[test]
fn exact_click_and_both_outcomes_once_for_every_action() {
    let basic = Action::Trade {
        panel: KEY,
        offer: Trade::Basic,
        expected_inventory_revision: BAG,
    };
    for action in [VIEW, CLOSE, basic, ACCEPT, DELIVER] {
        for success in [false, true] {
            let mut f = Frame::new();
            if action == DELIVER {
                f.select(panel(Holder::Mine { accepted_at: 0 }));
            } else if action != VIEW {
                f.select(panel(Holder::Posted));
            }
            let mut d = f.start();
            let request = submit(&mut d, action);
            assert_eq!(
                (request.player_id, request.generation, request.request_id),
                (PLAYER, LIFE, 1)
            );
            assert_eq!(d.display.inventory_revision, BAG);
            assert_eq!(
                d.display.panel.as_ref().map(|p| p.key),
                action.expected_panel()
            );
            assert_eq!(d.submit(click(VIEW), never), Err(SubmitError::Pending));

            // The target may already be out of view at publication time.
            f.public = None;
            f.view.selection = None;
            if action == DELIVER {
                if success {
                    f.view.tracking = TrackingPage::default();
                    f.view.scores.valley_aid = 1;
                } else {
                    // Keep it nearby and tracked even without selection.
                    f.public = Some(panel(Holder::Mine { accepted_at: 0 }));
                }
            } else if action == ACCEPT && success {
                f.public = Some(panel(Holder::Mine { accepted_at: 0 }));
                f.view.tracking.rows.push(claim(NPC));
                f.view.tracking.total = 1;
            }
            if success && matches!(action, Action::Trade { .. } | Action::Deliver { .. }) {
                f.world.inventory.revision += 1;
            }
            f.view.receipt = Some(receipt(1, success));
            let effects = f.apply(&mut d);
            assert_eq!(effects.resident, Some((request, receipt(1, success))));
            assert_eq!(effects.page, None);
            assert_eq!(d.pending_resident(), None);
            assert_eq!(d.display.inventory_revision, f.world.inventory.revision);
            assert_eq!(f.apply(&mut d), Effects::default());
        }
    }
}

#[test]
fn requires_published_target_living_owner_and_valid_click_not_greeting() {
    let mut f = Frame::new();
    let mut d = f.start();
    for c in [
        Interaction {
            player_id: PLAYER + 1,
            ..click(VIEW)
        },
        Interaction {
            generation: LIFE + 1,
            ..click(VIEW)
        },
    ] {
        assert_eq!(d.submit(c, never), Err(SubmitError::Stale));
    }
    for c in [
        Interaction {
            yaw: f32::NAN,
            ..click(VIEW)
        },
        Interaction {
            pitch: 1.6,
            ..click(VIEW)
        },
        click(Action::View { id: PLAYER }),
        click(Action::Accept {
            panel: KEY,
            serial: 0,
        }),
        click(Action::Trade {
            panel: KEY,
            offer: Trade::Basic,
            expected_inventory_revision: MAX_REQUEST + 1,
        }),
    ] {
        assert!(matches!(d.submit(c, never), Err(SubmitError::Invalid(_))));
    }
    assert_eq!(
        d.submit(click(Action::View { id: REMOTE }), never),
        Err(SubmitError::Unavailable)
    );
    f.public = None;
    assert_eq!(f.apply(&mut d), Effects::default());
    assert_eq!(d.submit(click(VIEW), never), Err(SubmitError::Unavailable));
    f.public = Some(panel(Holder::Posted));
    assert_eq!(f.apply(&mut d), Effects::default());
    assert_eq!(submit(&mut d, VIEW).request_id, 1);
}

#[test]
fn only_selected_panel_grants_access_even_with_matching_notice_and_tracking() {
    let mut f = Frame::new();
    f.select(panel(Holder::Mine { accepted_at: 0 }));
    f.view.selection = None;
    let mut d = f.start();
    for action in [CLOSE, TRADE, ACCEPT, DELIVER] {
        assert_eq!(d.submit(click(action), never), Err(SubmitError::Stale));
    }
    f.vehicle(false);
    assert_eq!(f.apply(&mut d), Effects::default());
    assert_eq!(d.submit(click(DELIVER), never), Err(SubmitError::Stale));
    assert_eq!(submit(&mut d, VIEW).request_id, 1);
}

#[test]
fn trade_ack_can_replace_token_then_vehicle_can_replace_selection() {
    let mut f = Frame::new();
    f.select(panel(Holder::Posted));
    let mut d = f.start();
    let trade = submit(
        &mut d,
        Action::Trade {
            panel: KEY,
            offer: Trade::Basic,
            expected_inventory_revision: BAG,
        },
    );
    let mut changed = panel(Holder::Posted);
    changed.key.token += 1;
    changed.key.revision += 1;
    f.select(changed);
    f.world.inventory.revision += 1;
    f.view.receipt = Some(receipt(1, true));
    assert_eq!(f.apply(&mut d).resident, Some((trade, receipt(1, true))));
    for action in [CLOSE, TRADE, ACCEPT] {
        assert_eq!(d.submit(click(action), never), Err(SubmitError::Stale));
    }
    let fresh = Action::Trade {
        panel: changed.key,
        offer: Trade::Trusted,
        expected_inventory_revision: BAG + 1,
    };
    let denied = submit(&mut d, fresh);
    assert_eq!(denied.request_id, 2);
    f.vehicle(false);
    f.view.receipt = Some(receipt(2, false));
    assert_eq!(f.apply(&mut d).resident, Some((denied, receipt(2, false))));
    assert_eq!(d.submit(click(fresh), never), Err(SubmitError::Stale));
}

#[test]
fn changed_bag_token_revision_serial_and_holder_never_reprice_a_click() {
    for holder in [
        Holder::Posted,
        Holder::Mine { accepted_at: 0 },
        Holder::Other { accepted_at: 0 },
    ] {
        let mut f = Frame::new();
        f.select(panel(holder));
        let mut d = f.start();
        for key in [
            PanelKey {
                token: KEY.token + 1,
                ..KEY
            },
            PanelKey {
                revision: KEY.revision + 1,
                ..KEY
            },
        ] {
            assert_eq!(
                d.submit(click(Action::Close { panel: key }), never),
                Err(SubmitError::Stale)
            );
        }
        for action in [
            Action::Accept {
                panel: KEY,
                serial: 2,
            },
            Action::Deliver {
                panel: KEY,
                serial: 2,
                expected_inventory_revision: BAG,
            },
        ] {
            assert_eq!(d.submit(click(action), never), Err(SubmitError::Stale));
        }
        if holder != Holder::Posted {
            assert_eq!(d.submit(click(ACCEPT), never), Err(SubmitError::Stale));
        }
        if !matches!(holder, Holder::Mine { .. }) {
            assert_eq!(d.submit(click(DELIVER), never), Err(SubmitError::Stale));
        }
        f.world.inventory.revision += 1;
        assert_eq!(f.apply(&mut d), Effects::default());
        for action in [TRADE, DELIVER] {
            assert_eq!(d.submit(click(action), never), Err(SubmitError::Stale));
        }
        let action = match holder {
            Holder::Posted => ACCEPT,
            Holder::Mine { .. } => Action::Deliver {
                panel: KEY,
                serial: 1,
                expected_inventory_revision: BAG + 1,
            },
            Holder::Other { .. } => CLOSE,
        };
        assert_eq!(submit(&mut d, action).request_id, 1);
    }
}

#[test]
fn a_new_token_alone_invalidates_the_displayed_quote() {
    let mut f = Frame::new();
    f.select(panel(Holder::Posted));
    let mut d = f.start();
    let mut refreshed = panel(Holder::Posted);
    refreshed.key.token += 1;
    refreshed.scores.valley_aid -= 1;
    f.select(refreshed);
    assert_eq!(f.apply(&mut d), Effects::default());
    for action in [CLOSE, TRADE, ACCEPT] {
        assert_eq!(d.submit(click(action), never), Err(SubmitError::Stale));
    }
    assert_eq!(
        submit(
            &mut d,
            Action::Close {
                panel: refreshed.key
            }
        )
        .request_id,
        1
    );
}
