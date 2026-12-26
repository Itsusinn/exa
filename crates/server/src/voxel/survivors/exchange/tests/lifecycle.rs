use super::*;

#[test]
fn malformed_forged_and_old_requests_cannot_poison_the_real_stream() {
    let (mut roster, [medic, ..]) = setup(0);
    let mut p = Player::new(&roster, A);
    let other = Player::new(&roster, B).who;
    let access = Access::Granted(medic);
    let posted = p.open(&mut roster, 0, medic);
    let receipt = p.session.receipt(p.who).cloned();
    let high = p.request(i64::MAX as u64, accept(posted));
    let impostor = Recipient {
        owner: other.owner,
        ..p.who
    };
    let wrong_connection = Recipient {
        player_id: other.player_id,
        ..p.who
    };
    let next_life = Recipient {
        owner: Character::new(p.who.owner.uuid(), 2).unwrap(),
        ..p.who
    };
    assert!(Session::new(next_life, &roster).is_none());
    assert!(Session::new(
        Recipient {
            player_id: 0,
            ..p.who
        },
        &roster
    )
    .is_none());
    assert!(p.session.panel(impostor).is_none());
    assert!(p.session.receipt(wrong_connection).is_none());
    for (current, req) in [
        (impostor, high),
        (wrong_connection, high),
        (next_life, high),
        (
            p.who,
            wire::Request {
                player_id: other.player_id,
                ..high
            },
        ),
        (
            p.who,
            wire::Request {
                generation: 2,
                ..high
            },
        ),
        (
            p.who,
            wire::Request {
                yaw: f32::NAN,
                ..high
            },
        ),
        (
            p.who,
            wire::Request {
                request_id: 0,
                ..high
            },
        ),
        (
            p.who,
            wire::Request {
                request_id: high.request_id + 1,
                ..high
            },
        ),
        (
            p.who,
            wire::Request {
                action: trade(posted, Trade::Basic, high.request_id + 1),
                ..high
            },
        ),
        (
            p.who,
            wire::Request {
                action: Action::Accept {
                    panel: posted.key,
                    serial: 0,
                },
                ..high
            },
        ),
    ] {
        assert!(p
            .session
            .handle(current, access, clock(0), &mut roster, &mut p.bag, req)
            .is_none());
        assert_eq!(p.session.receipt(p.who), receipt.as_ref());
        assert_eq!(p.view(), posted);
    }
    assert!(p.send(&mut roster, 0, access, accept(posted)).success);
    assert_eq!(roster.pending(p.who.owner).count(), 1);
}

#[test]
fn failed_payment_remains_consumed_after_inventory_changes_and_late_packets() {
    let (mut roster, [medic, ..]) = setup(0);
    let mut p = Player::new(&roster, A);
    let access = Access::Granted(medic);
    let view = p.open(&mut roster, 0, medic);
    let action = trade(view, Trade::Basic, 0);
    let failed = p.send(&mut roster, 0, access, action);
    assert!(
        !failed.success && failed.message.contains("物资不足"),
        "Missing insufficient supplies rejection"
    );
    p.bag.slots[0] = Some(stack(Good::Plank, 3));
    p.bag.revision = 1;
    let before = p.bag.clone();
    let valid = trade(view, Trade::Basic, 1);
    for req in [
        p.request(2, action),
        p.request(2, valid),
        p.request(1, valid),
    ] {
        assert!(p
            .session
            .handle(p.who, access, clock(0), &mut roster, &mut p.bag, req)
            .is_none());
        assert_eq!(p.session.receipt(p.who), Some(&failed));
        assert_eq!(p.bag, before);
        assert_eq!(p.view(), view);
    }
    let mismatch = p.send(&mut roster, 0, access, action);
    assert!(
        !mismatch.success && mismatch.message.contains("背包已变化"),
        "Missing stale purchase inventory rejection"
    );
    assert_eq!(p.bag, before);
    p.exchange(&mut roster, 0, medic, barter::Choice::Trade(Offer::Basic));
}

#[test]
fn access_is_explicit_target_specific_and_rechecked_on_refresh_and_mutation() {
    let (mut roster, [medic, other, ..]) = setup(0);
    let mut p = Player::new(&roster, A);
    p.bag.slots[0] = Some(stack(Good::Plank, 3));
    let before = p.bag.clone();
    let forged = Identity {
        uuid: other.uuid,
        ..medic
    };
    for denied in [
        Access::Denied,
        Access::Granted(other),
        Access::Granted(forged),
    ] {
        let refused = p.send(
            &mut roster,
            0,
            denied,
            Action::View {
                id: medic.network_id,
            },
        );
        assert!(!refused.success && refused.message == DENIED);
        assert!(p.session.panel(p.who).is_none());
        let open = p.open(&mut roster, 0, medic);
        assert!(
            !p.send(&mut roster, 0, denied, trade(open, Trade::Basic, 0))
                .success
        );
        assert!(p.session.panel(p.who).is_none());
        assert_eq!(p.bag, before);
        let reopened = p.open(&mut roster, 0, medic);
        assert_eq!(reopened.stock, open.stock);
        assert!(p
            .session
            .refresh(p.who, denied, clock(0), &mut roster)
            .is_none());
        assert!(p.session.panel(p.who).is_none());
        assert!(
            !p.send(&mut roster, 0, Access::Granted(medic), accept(reopened))
                .success
        );
    }
    let last = p.open(&mut roster, 0, medic);
    p.session.revoke();
    assert!(p
        .session
        .refresh(p.who, Access::Granted(medic), clock(0), &mut roster)
        .is_none());
    assert!(
        !p.send(&mut roster, 0, Access::Granted(medic), accept(last))
            .success
    );
    assert_eq!(roster.pending(p.who.owner).count(), 0);
}

#[test]
fn denial_for_another_resident_consumes_the_request_but_preserves_the_open_quote() {
    let (mut roster, [medic, other, ..]) = setup(0);
    let mut p = Player::new(&roster, A);
    p.bag.slots[0] = Some(stack(Good::Plank, 3));
    let before = p.bag.clone();
    let previous = p.open(&mut roster, 0, other);
    let current = p.open(&mut roster, 0, medic);
    let access = Access::Granted(medic);
    let purchase = trade(previous, Trade::Basic, 0);
    for (granted, action, reason) in [
        (
            Access::Denied,
            Action::View {
                id: other.network_id,
            },
            DENIED,
        ),
        (access, purchase, DENIED),
        (Access::Granted(other), purchase, STALE),
    ] {
        let failed = p.send(&mut roster, 1, granted, action);
        assert!(!failed.success);
        assert_eq!(failed.message, reason);
        assert_eq!(failed.id, other.network_id);
        let replay = p.request(failed.request_id, trade(current, Trade::Basic, 0));
        assert!(p
            .session
            .handle(p.who, access, clock(1), &mut roster, &mut p.bag, replay)
            .is_none());
        assert_eq!(p.session.receipt(p.who), Some(&failed));
        assert_eq!(p.view(), current);
        assert_eq!(p.bag, before);
    }
    p.exchange(&mut roster, 1, medic, barter::Choice::Trade(Offer::Basic));
}

#[test]
fn closed_quote_cannot_reopen_on_replay_or_close_a_fresh_view() {
    let (mut roster, [medic, ..]) = setup(0);
    let mut p = Player::new(&roster, A);
    let access = Access::Granted(medic);
    let first = p.open(&mut roster, 0, medic);
    let close = Action::Close { panel: first.key };
    let closed = p.send(&mut roster, 0, Access::Denied, close);
    assert!(closed.success);
    let replay = p.request(
        closed.request_id,
        Action::View {
            id: medic.network_id,
        },
    );
    assert!(p
        .session
        .handle(p.who, access, clock(0), &mut roster, &mut p.bag, replay)
        .is_none());
    assert_eq!(p.session.receipt(p.who), Some(&closed));
    assert!(p.session.panel(p.who).is_none());

    let fresh = p.open(&mut roster, 0, medic);
    assert_ne!(first.key.token, fresh.key.token);
    assert_eq!(first.key.revision, fresh.key.revision);
    let stale_close = p.send(&mut roster, OFFER_TICKS, Access::Denied, close);
    assert!(!stale_close.success && stale_close.message == STALE);
    assert_eq!(p.view(), fresh);

    // Unlike a stale close, a stale mutation for the open resident refreshes time.
    let stale_claim = p.send(&mut roster, OFFER_TICKS, access, accept(first));
    assert!(!stale_claim.success && stale_claim.message == STALE);
    assert_eq!(p.view().tick, OFFER_TICKS);
    assert!(matches!(p.view().phase, Phase::Waiting { .. }));
    assert_eq!(roster.pending(p.who.owner).count(), 0);
}

#[test]
fn tick_only_refresh_preserves_key_but_close_reopen_and_switch_invalidate_it() {
    let (mut roster, [medic, other, ..]) = setup(0);
    let mut p = Player::new(&roster, A);
    let first = p.open(&mut roster, 0, medic);
    let refreshed = p.refresh(&mut roster, 1, medic);
    assert_eq!(refreshed.tick, 1);
    assert_eq!(refreshed.key, first.key);
    let reopened = p.open(&mut roster, 1, medic);
    assert_ne!(reopened.key.token, first.key.token);
    let close = Action::Close {
        panel: reopened.key,
    };
    assert!(p.send(&mut roster, 2, Access::Denied, close).success);
    assert!(p.session.panel(p.who).is_none());
    let second = p.open(&mut roster, 2, medic);
    assert_ne!(first.key.token, second.key.token);
    assert_eq!(first.key.revision, second.key.revision);
    assert!(!p.send(&mut roster, 2, Access::Denied, close).success);
    assert!(
        !p.send(&mut roster, 2, Access::Granted(medic), accept(first))
            .success
    );
    assert_eq!(p.view(), second);
    let switched = p.open(&mut roster, 2, other);
    assert_ne!(second.key.token, switched.key.token);
    assert!(
        !p.send(&mut roster, 2, Access::Granted(medic), accept(second))
            .success
    );
    assert_eq!(p.view(), switched);
    assert_ne!(second.key.token, p.open(&mut roster, 2, medic).key.token);
}

#[test]
fn reconnect_recovers_real_claim_but_rejects_previous_session_key_and_retired_life() {
    let (mut roster, [medic, ..]) = setup(0);
    let mut p = Player::new(&roster, A);
    let access = Access::Granted(medic);
    let posted = p.open(&mut roster, 0, medic);
    assert!(p.send(&mut roster, 0, access, accept(posted)).success);
    let old = p.view();
    p.session = Session::new(p.who, &roster).unwrap();
    assert!(p.session.receipt(p.who).is_none() && p.session.panel(p.who).is_none());
    let mine = p.open(&mut roster, 1, medic);
    assert_eq!(mine.phase, old.phase);
    assert_eq!(mine.key.revision, old.key.revision);
    assert_ne!(mine.key.token, old.key.token);
    p.bag.slots[1] = Some(stack(Good::Drink, 2));
    assert!(!p.send(&mut roster, 1, access, deliver(old, 0)).success);
    assert_eq!(count(&p.bag, Good::Drink), 2);
    p.exchange(
        &mut roster,
        2,
        medic,
        barter::Choice::Deliver {
            serial: mine.serial,
        },
    );
    let req = p.request(4, trade(p.view(), Trade::Basic, 1));
    roster.retire(clock(3), p.who.owner).unwrap();
    assert!(Session::new(p.who, &roster).is_none());
    assert!(p
        .session
        .handle(p.who, access, clock(3), &mut roster, &mut p.bag, req)
        .is_none());
    let owner = roster
        .start_life(
            p.who.owner.uuid(),
            CharacterLife {
                generation: 2,
                died_at: None,
            },
        )
        .unwrap();
    let successor = Recipient { owner, ..p.who };
    assert!(p.session.panel(successor).is_none());
    p.session = Session::new(successor, &roster).unwrap();
    p.who = successor;
    assert!(p
        .session
        .handle(successor, access, clock(3), &mut roster, &mut p.bag, req)
        .is_none());
    assert!(p.session.receipt(successor).is_none());
    let fresh = p.open(&mut roster, 3, medic);
    assert_eq!((fresh.scores.generation, fresh.scores.valley_aid), (2, 0));
}

#[test]
fn last_offer_and_delivery_ticks_are_usable_after_refresh() {
    let (mut roster, [medic, ..]) = setup(0);
    let mut p = Player::new(&roster, A);
    let posted = p.open(&mut roster, 0, medic);
    let at = OFFER_TICKS - 1;
    assert!(
        p.send(&mut roster, at, Access::Granted(medic), accept(posted))
            .success
    );
    let deadline = at + DELIVERY_TICKS;
    let old = p.view();
    assert!(old.preview_at(deadline - 1).is_err());
    let fresh = p.refresh(&mut roster, deadline - 2, medic);
    assert_ne!(old.key.token, fresh.key.token);
    assert_eq!(old.phase, fresh.phase);
    p.bag.slots[0] = Some(stack(Good::Drink, 2));
    p.exchange(
        &mut roster,
        deadline - 1,
        medic,
        barter::Choice::Deliver {
            serial: fresh.serial,
        },
    );
    assert_eq!(p.view().scores.valley_aid, 1);
}

#[test]
fn stale_actions_keep_expiry_restock_and_exactly_one_default() {
    let (mut roster, [medic, ..]) = setup(0);
    let mut p = Player::new(&roster, A);
    let access = Access::Granted(medic);
    let posted = p.open(&mut roster, 0, medic);
    assert!(
        !p.send(&mut roster, OFFER_TICKS, access, accept(posted))
            .success
    );
    assert!(matches!(p.view().phase, Phase::Waiting { .. }));
    assert_eq!(p.view().scores.valley_aid, 0);
    let reissued = p.refresh(&mut roster, SUPPLY_TICKS, medic);
    assert_eq!(reissued.stock.bandages, posted.stock.bandages + 1);
    assert_ne!(posted.serial, reissued.serial);
    assert!(
        p.send(&mut roster, SUPPLY_TICKS, access, accept(reissued))
            .success
    );
    p.bag.slots[0] = Some(stack(Good::Drink, 2));
    let before = p.bag.clone();
    let deadline = SUPPLY_TICKS + DELIVERY_TICKS;
    let old = p.view();
    let real = roster
        .panel(clock(SUPPLY_TICKS), medic.network_id, p.who.owner)
        .unwrap();
    let due = real.ledger.advance(deadline, Some(real.actor)).unwrap();
    assert!(due.supply.specialty_added > 0 && due.default.is_some());
    for _ in 0..2 {
        let late = p.send(&mut roster, deadline, access, deliver(old, 0));
        assert!(!late.success);
        assert_eq!(p.bag, before);
        assert_eq!(
            p.view().stock,
            wire::Supplies::from(due.after.fields().stock.fields())
        );
        assert_eq!(p.view().scores.valley_aid, -1);
        assert_eq!(roster.pending(p.who.owner).count(), 0);
    }
}

#[test]
fn distant_default_invalidates_the_same_revision_on_prepare_and_proactive_refresh() {
    for proactive in [false, true] {
        let (mut roster, [medic, _, mechanic]) = setup(0);
        let mut p = Player::new(&roster, A);
        let posted = p.open(&mut roster, 5, medic);
        assert!(
            p.send(&mut roster, 5, Access::Granted(medic), accept(posted))
                .success
        );
        let due = 5 + DELIVERY_TICKS;
        let local = p.open(&mut roster, due - 1, mechanic);
        p.bag.slots[0] = Some(stack(Good::Plank, 4));
        let before = p.bag.clone();
        if proactive {
            roster.advance(clock(due)).unwrap();
            p.refresh(&mut roster, due, mechanic);
        }
        let stale = p.send(
            &mut roster,
            due,
            Access::Granted(mechanic),
            trade(local, Trade::Basic, 0),
        );
        assert!(!stale.success && stale.message == STALE);
        let fresh = p.view();
        assert_eq!(fresh.stock, local.stock);
        assert_eq!(fresh.key.revision, local.key.revision);
        assert_ne!(fresh.key.token, local.key.token);
        assert_eq!((fresh.scores.valley_aid, fresh.scores.road_crew), (-1, 0));
        assert_eq!(before, p.bag);
        p.exchange(
            &mut roster,
            due,
            mechanic,
            barter::Choice::Trade(Offer::Basic),
        );
    }
}

#[test]
fn signed_limits_never_wrap_or_reclassify_a_committed_claim() {
    let max = i64::MAX as u64;
    let counter = AtomicU64::new(max - 1);
    assert_eq!(issue(&counter), Some(max));
    assert_eq!(issue(&counter), None);
    assert_eq!(counter.load(Ordering::Relaxed), max);

    let tick = max - SUPPLY_TICKS;
    let (mut roster, [medic, ..]) = setup(tick);
    let mut p = Player::new(&roster, A);
    p.bag.revision = max;
    p.bag.slots[0] = Some(stack(Good::Plank, 3));
    let before = p.bag.clone();
    let access = Access::Granted(medic);
    let posted = p.open(&mut roster, tick, medic);
    let rejected = p.send(&mut roster, tick, access, trade(posted, Trade::Basic, max));
    assert!(
        !rejected.success && rejected.message.contains("上限"),
        "Missing signed limit rejection"
    );
    assert_eq!(p.bag, before);
    let req = p.request(max, accept(posted));
    let receipt = p
        .session
        .handle(p.who, access, clock(tick), &mut roster, &mut p.bag, req)
        .unwrap();
    assert!(receipt.success && receipt.matches(&req));
    receipt.validate().unwrap();
    assert!(p.session.panel(p.who).is_none());
    assert_eq!(
        roster.pending(p.who.owner).collect::<Vec<_>>(),
        [medic.network_id]
    );
    assert_eq!(p.bag, before);
    assert!(p
        .session
        .handle(p.who, access, clock(tick), &mut roster, &mut p.bag, req)
        .is_none());
}

#[test]
fn delivery_is_installed_once_even_when_cooldown_cannot_be_displayed() {
    // Deadline and next caravan fit exactly. The cooldown after a successful
    // last-tick delivery cannot be represented by the UI.
    let max = i64::MAX as u64;
    let start = max - DELIVERY_TICKS;
    let (mut roster, [medic, ..]) = setup(start);
    let mut p = Player::new(&roster, A);
    let access = Access::Granted(medic);
    let posted = p.open(&mut roster, start, medic);
    assert!(p.send(&mut roster, start, access, accept(posted)).success);
    let last = p.refresh(&mut roster, max - 1, medic);
    p.bag.slots[0] = Some(stack(Good::Drink, 2));
    let action = deliver(last, 0);
    let paid = p.send(&mut roster, max - 1, access, action);
    assert!(paid.success);
    assert!(p.session.panel(p.who).is_none());
    assert_eq!(p.bag.revision, 1);
    assert_eq!(count(&p.bag, Good::Drink), 0);
    assert_eq!(count(&p.bag, Good::Bandage), 2);
    assert!(!p.send(&mut roster, max - 1, access, action).success);
    assert_eq!(p.bag.revision, 1);
    let real = roster
        .panel(clock(max - 1), medic.network_id, p.who.owner)
        .unwrap();
    assert_eq!(real.actor.reputation.score(Faction::ValleyAid), 1);
    assert_eq!(real.ledger.fields().stock.count(Good::Drink), 2);
    assert_eq!(roster.pending(p.who.owner).count(), 0);
}
