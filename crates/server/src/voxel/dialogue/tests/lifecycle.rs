use super::*;
use exa_model::relief::{Character, DELIVERY_TICKS, OFFER_TICKS, SUPPLY_TICKS};

#[test]
fn malformed_impersonated_duplicate_and_reordered_packets_are_inert() {
    let (mut w, target, _peer) = room(None);
    let view = open(&mut w, 1, target);
    let req = Request {
        request_id: 8,
        ..request(&w, 1, Action::Close { panel: view.key })
    };
    run(
        &mut w,
        Request {
            action: trade(view, Trade::Trusted, 0),
            request_id: 5,
            ..req
        },
        false,
    );
    let result = w.community_receipt(1).cloned();
    let bag = w.players[&1].character.inventory.clone();
    let visits = w.npcs.visits();
    for bad in [
        Request {
            player_id: 2,
            ..req
        },
        Request {
            generation: 2,
            ..req
        },
        Request {
            request_id: 0,
            ..req
        },
        Request {
            request_id: u64::MAX,
            ..req
        },
        Request {
            pitch: f32::NAN,
            ..req
        },
        Request {
            action: Action::View { id: 1 },
            ..req
        },
        Request {
            request_id: 5,
            ..req
        },
        Request {
            request_id: 2,
            action: Action::View { id: target },
            ..req
        },
    ] {
        w.community_command(1, bad);
        assert_eq!(w.community_receipt(1), result.as_ref());
    }
    assert_eq!(w.npcs.visits(), visits);
    assert_eq!(w.players[&1].character.inventory, bag);
    assert_eq!(panel(&mut w, 1), view);
    run(&mut w, req, true);
    assert!(w.community_panel(1).is_none());
}

#[test]
fn only_registered_live_survival_connections_can_read_or_change_private_state() {
    let (mut w, target, peer) = room(None);
    let (tx, _guest) = mpsc::channel(64);
    w.register_player(2, tx).unwrap();
    let guest = request(&w, 2, Action::View { id: target });
    w.community_command(2, guest);
    assert!(w.players[&2].actions.dialogue.is_none());
    let view = open(&mut w, 1, target);
    let req = request(&w, 1, accept(view));
    let result = w.community_receipt(1).cloned();
    w.mode = GameMode::Sandbox;
    w.community_command(1, req);
    assert!(w.community_receipt(1).is_none());
    w.mode = GameMode::Survival;
    w.players.get_mut(&1).unwrap().profile.uuid = Some([9; 16]);
    w.community_command(1, req);
    assert!(w.community_receipt(1).is_none());
    w.players.get_mut(&1).unwrap().profile.uuid = Some([1; 16]);
    w.players.get_mut(&1).unwrap().character.life.generation = 2;
    w.community_command(
        1,
        Request {
            generation: 2,
            ..req
        },
    );
    assert!(w.community_receipt(1).is_none());
    w.players.get_mut(&1).unwrap().character.life.generation = 1;
    assert_eq!(w.community_receipt(1), result.as_ref());
    assert_eq!(panel(&mut w, 1), view);
    drop(peer);
    w.community_command(1, req);
    assert!(w.community_receipt(1).is_none());
    assert!(w.community_panel(1).is_none());
    let owner = Character::new([1; 16], 1).unwrap();
    assert_eq!(roster(&w).pending(owner).count(), 0);
}

#[test]
fn strict_close_works_without_gaze_and_retains_watermark_across_revoke() {
    let (mut w, target, _peer) = room(None);
    let first = open(&mut w, 1, target);
    let fresh = open(&mut w, 1, target);
    assert_ne!(first.key.token, fresh.key.token);
    send(&mut w, 1, Action::Close { panel: first.key }, false);
    assert_eq!(panel(&mut w, 1), fresh);
    let mut req = request(&w, 1, Action::Close { panel: fresh.key });
    req.yaw = 0.;
    w.players.get_mut(&1).unwrap().actions.open_container = Some([-14, 15, -9]);
    run(&mut w, req, true);
    w.players.get_mut(&1).unwrap().actions.open_container = None;
    let replay = Request {
        action: Action::View { id: target },
        yaw: w.players[&1].character.yaw,
        ..req
    };
    w.community_command(1, replay);
    assert!(w.community_panel(1).is_none());
    let old = send(&mut w, 1, Action::View { id: target }, true);
    w.players.get_mut(&1).unwrap().character.yaw = 0.;
    assert!(w.community_panel(1).is_none());
    face(&mut w, 1, NEAR, target);
    w.community_command(1, old);
    assert!(w.community_panel(1).is_none());
    assert_eq!(w.community_receipt(1).unwrap().request_id, old.request_id);
}

#[test]
fn death_successor_and_same_id_same_uuid_reconnect_start_clean() {
    let (mut w, target, _peer) = room(None);
    let posted = open(&mut w, 1, target);
    send(&mut w, 1, accept(posted), true);
    let prior = panel(&mut w, 1);
    let late = request(&w, 1, deliver(prior, 0));
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.community_command(1, late);
    assert!(w.community_receipt(1).is_none() && w.community_panel(1).is_none());
    w.end_life(1);
    assert!(w.players[&1].actions.dialogue.is_none());
    assert_eq!(
        roster(&w)
            .pending(Character::new([1; 16], 1).unwrap())
            .count(),
        0
    );
    w.community_command(1, late);
    assert!(w.players[&1].actions.dialogue.is_none());
    w.new_character(1, 1);
    assert_eq!(w.players[&1].character.life.generation, 2);
    face(&mut w, 1, NEAR, target);
    w.community_command(1, late);
    assert!(w.players[&1].actions.dialogue.is_none());
    let next = open(&mut w, 1, target);
    assert_eq!(next.scores.generation, 2);
    assert_eq!(next.scores.valley_aid, 0);
    let result = w.community_receipt(1).cloned();
    assert_eq!(result.as_ref().unwrap().request_id, 1);
    w.community_command(1, late);
    assert_eq!(w.community_receipt(1), result.as_ref());
    assert_eq!(panel(&mut w, 1), next);
    w.unregister_player(1);
    let _new = login(&mut w, 1);
    face(&mut w, 1, NEAR, target);
    assert!(w.community_receipt(1).is_none() && w.community_panel(1).is_none());
    let again = open(&mut w, 1, target);
    assert_eq!(w.community_receipt(1).unwrap().request_id, 1);
    assert_ne!(next.key.token, again.key.token);
    send(&mut w, 1, Action::Close { panel: next.key }, false);
    assert_eq!(panel(&mut w, 1), again);
}

fn advance(w: &mut VoxelWorld, tick: u64) {
    while w.clock.elapsed_ticks() < tick {
        w.advance_calendar().unwrap();
    }
}

#[test]
fn distant_default_invalidates_a_quote_even_when_its_stock_revision_is_unchanged() {
    let depot = record(Faction::RoadCrew, [21.5, 15., -8.5]);
    let other = depot.patrol.identity.network_id;
    let (mut w, target, _peer) = room(Some(depot));
    supply(&mut w, 1, Faction::RoadCrew);
    advance(&mut w, 5);
    let posted = open(&mut w, 1, target);
    send(&mut w, 1, accept(posted), true);
    let due = 5 + DELIVERY_TICKS;
    advance(&mut w, due - 1);
    face(&mut w, 1, [19., 15., -8.5], other);
    let quote = open(&mut w, 1, other);
    advance(&mut w, due);
    send(&mut w, 1, trade(quote, Trade::Basic, 0), false);
    let changed = panel(&mut w, 1);
    assert_eq!(changed.stock, quote.stock);
    assert_eq!(changed.key.revision, quote.key.revision);
    assert_ne!(changed.key.token, quote.key.token);
    assert_eq!(changed.scores.valley_aid, -1);
    send(&mut w, 1, trade(changed, Trade::Basic, 0), true);
}

#[test]
fn unchanged_display_keeps_key_and_expiry_is_independent_of_refresh_and_delivery() {
    let (mut w, target, _peer) = room(None);
    supply(&mut w, 1, Faction::ValleyAid);
    let first = open(&mut w, 1, target);
    for tick in 1..=4 {
        advance(&mut w, tick);
        let fresh = panel(&mut w, 1);
        assert_eq!(fresh.tick, tick);
        assert_eq!(fresh.key, first.key);
    }
    advance(&mut w, OFFER_TICKS);
    send(&mut w, 1, accept(first), false);
    assert!(matches!(panel(&mut w, 1).phase, Phase::Waiting { .. }));
    advance(&mut w, SUPPLY_TICKS);
    let posted = panel(&mut w, 1);
    assert_ne!(posted.key.token, first.key.token);
    send(&mut w, 1, accept(posted), true);
    let mine = panel(&mut w, 1);
    let owner = Character::new([1; 16], 1).unwrap();
    assert_eq!(roster(&w).pending(owner).count(), 1);
    advance(&mut w, SUPPLY_TICKS + DELIVERY_TICKS);
    assert_eq!(roster(&w).pending(owner).count(), 0);
    assert_eq!(
        roster(&w)
            .standing(owner)
            .unwrap()
            .reputation
            .score(Faction::ValleyAid),
        -1
    );
    for _ in 0..2 {
        send(&mut w, 1, deliver(mine, 0), false);
        let expired = panel(&mut w, 1);
        assert_eq!(expired.scores.valley_aid, -1);
        assert_ne!(expired.key, mine.key);
    }
}
