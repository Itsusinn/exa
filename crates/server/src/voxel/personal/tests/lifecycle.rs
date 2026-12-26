use super::*;

fn clean(frame: &PrivateSnapshot) {
    assert_eq!(frame.tracking.request_id, 0);
    assert_eq!(frame.tracking.after, None);
    assert!(frame.selection.is_none());
    assert!(frame.receipt.is_none());
    assert!(frame.vehicle_result.is_none());
}

fn active(w: &mut VoxelWorld) -> PrivateSnapshot {
    accept(w, 1, resident(0));
    vehicle(w, 1, VehicleAction::Inspect { id: 77 }, false);
    let frame = seek(w, page(1, 17, Some(u32::MAX)));
    assert!(frame.selection.is_some() && frame.receipt.is_some() && frame.vehicle_result.is_some());
    assert_eq!(frame.tracking.total, 1);
    assert!(frame.tracking.rows.is_empty());
    frame
}

#[test]
fn missing_guests_sandbox_and_closed_connections_cannot_read_or_advance() {
    let (mut w, peer) = room(1);
    let live = active(&mut w);
    let public = scene(&w, 1);
    let (tx, _guest) = mpsc::channel(64);
    w.register_player(2, tx).unwrap();
    for id in [2, 3] {
        w.tracking_request(id, page(id, 18, None)).unwrap();
        assert!(w.private_snapshot(id, &public).unwrap().is_none());
    }
    assert!(w.players[&2].actions.tracking.is_none());
    let next = page(1, 18, None);
    w.mode = GameMode::Sandbox;
    w.tracking_request(1, next).unwrap();
    assert!(w.private_snapshot(1, &public).unwrap().is_none());
    w.mode = GameMode::Survival;
    assert_eq!(read(&mut w, 1), live);
    drop(peer);
    w.tracking_request(1, next).unwrap();
    assert!(w.private_snapshot(1, &public).unwrap().is_none());
    assert_eq!(
        w.players[&1].actions.tracking,
        Some(page(1, 17, Some(u32::MAX)))
    );
    w.unregister_player(1);
    assert!(w.private_snapshot(1, &public).unwrap().is_none());
    let _again = login(&mut w, 1);
    let restored = read(&mut w, 1);
    clean(&restored);
    assert_eq!(restored.tracking.rows[0].id, resident(0));
    seek(&mut w, page(1, 1, None));
}

#[test]
fn private_replies_share_life_checks_but_only_dialogue_needs_the_roster() {
    let (mut w, peer) = room(1);
    let live = active(&mut w);
    let public = scene(&w, 1);
    let hidden = |w: &mut VoxelWorld| {
        assert!(w.community_receipt(1).is_none());
        assert!(w.vehicle_result(1).is_none());
        assert!(w.private_snapshot(1, &public).unwrap().is_none());
    };

    let hp = w.players[&1].character.hp;
    for invalid in [0, -1] {
        w.players.get_mut(&1).unwrap().character.hp = invalid;
        hidden(&mut w);
    }
    w.players.get_mut(&1).unwrap().character.hp = hp;
    w.players.get_mut(&1).unwrap().character.life.died_at = Some(w.clock);
    hidden(&mut w);
    w.players.get_mut(&1).unwrap().character.life.died_at = None;

    // Garage receipts are connection-local. The combined frame still
    // rejects an inconsistent roster instead of publishing a partial view.
    let roster = w.frontier.roster.take();
    assert!(w.community_receipt(1).is_none());
    assert_eq!(w.vehicle_result(1), live.vehicle_result.as_ref());
    assert!(w.private_snapshot(1, &public).is_err());
    w.frontier.roster = roster;
    assert_eq!(read(&mut w, 1), live);
    drop(peer);
    hidden(&mut w);
}

#[test]
fn internal_binding_drift_is_diagnostic_even_with_an_empty_tail() {
    let (mut w, _peer) = room(1);
    let live = active(&mut w);
    let public = scene(&w, 1);
    let roster = w.frontier.roster.take();
    assert!(w.private_snapshot(1, &public).is_err());
    assert!(w.tracking_request(1, page(1, 18, None)).is_err());
    w.frontier.roster = roster;
    w.players.get_mut(&1).unwrap().character.life.generation = 2;
    assert!(w.private_snapshot(1, &public).is_err());
    assert!(w
        .tracking_request(
            1,
            PageRequest {
                generation: 2,
                ..page(1, 18, None)
            }
        )
        .is_err());
    w.players.get_mut(&1).unwrap().character.life.generation = 1;
    w.players.get_mut(&1).unwrap().profile.uuid = Some([9; 16]);
    assert!(w.private_snapshot(1, &public).is_err());
    w.players.get_mut(&1).unwrap().profile.uuid = Some([1; 16]);
    assert_eq!(read(&mut w, 1), live);
    let _other = login(&mut w, 2);
    let dialogue = w.players.get_mut(&1).unwrap().actions.dialogue.take();
    w.players.get_mut(&2).unwrap().actions.dialogue = dialogue;
    let second = scene(&w, 2);
    assert!(w.private_snapshot(2, &second).is_err());
    w.players.get_mut(&1).unwrap().actions.tracking = Some(page(2, 17, None));
    assert!(w.private_snapshot(1, &public).is_err());
}

#[test]
fn disconnect_after_preparation_discards_only_a_valid_projection() {
    let (mut w, peer) = room(1);
    let live = active(&mut w);
    let public = scene(&w, 1);
    let prepared = w.prepare_private(1).unwrap().unwrap();
    let stale = w.prepare_private(1).unwrap().unwrap();
    drop(peer);
    assert!(w.finish_private(prepared, None, &public).unwrap().is_none());
    w.advance_calendar().unwrap();
    assert_eq!(
        w.finish_private(stale, None, &public)
            .unwrap_err()
            .to_string(),
        "private snapshot for player 1: Clock"
    );
    assert_eq!(
        w.players[&1].actions.tracking.unwrap().request_id,
        live.tracking.request_id
    );
}

#[test]
fn changed_standing_rejects_an_empty_tail_even_after_access_is_lost() {
    let (mut w, _peer) = room(1);
    supply(&mut w);
    let before = active(&mut w);
    let prepared = w.prepare_private(1).unwrap().unwrap();
    deliver(&mut w, resident(0));
    w.players.get_mut(&1).unwrap().character.yaw = 0.;
    assert!(w.community_panel(1).is_none());
    assert_eq!(
        w.finish_private(prepared, None, &scene(&w, 1))
            .unwrap_err()
            .to_string(),
        "standing changed during private read"
    );
    let current = read(&mut w, 1);
    assert_eq!(current.scores.valley_aid, before.scores.valley_aid + 1);
    assert_eq!(current.tracking.request_id, before.tracking.request_id);
    assert_eq!(current.tracking.total, 0);
    assert_eq!(current.vehicle_result, before.vehicle_result);
}

#[test]
fn fatal_retirement_and_successor_do_not_inherit_the_watermark_or_receipts() {
    let (mut w, _peer) = room(1);
    active(&mut w);
    let public = scene(&w, 1);
    let late = page(1, 18, None);
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.tracking_request(1, late).unwrap();
    assert!(w.private_snapshot(1, &public).unwrap().is_none());
    assert_eq!(
        w.players[&1].actions.tracking,
        Some(page(1, 17, Some(u32::MAX)))
    );
    w.end_life(1);
    assert!(w.players[&1].actions.tracking.is_none());
    w.tracking_request(1, late).unwrap();
    assert!(w.private_snapshot(1, &public).unwrap().is_none());
    w.new_character(1, 1);
    w.tracking_request(1, late).unwrap();
    let fresh = read(&mut w, 1);
    clean(&fresh);
    assert_eq!(fresh.generation, 2);
    assert_eq!(fresh.tracking.total, 0);
    assert_eq!(fresh.scores.valley_aid, 0);
    seek(
        &mut w,
        PageRequest {
            generation: 2,
            ..page(1, 1, None)
        },
    );
}

#[test]
fn reconnect_while_dead_cannot_reopen_private_panels_or_replay_controls() {
    let (mut w, peer) = room(1);
    let old = active(&mut w);
    let input = PlayerInput {
        pickup: true,
        yaw: 1.,
        ..Default::default()
    };
    w.input_for_life(1, 1, 1, input).unwrap();
    let p = w.players.get_mut(&1).unwrap();
    let tool = p.character.inventory.slots[0]
        .as_ref()
        .unwrap()
        .instance
        .unwrap();
    p.hurt(injury::Damage::OutOfWorld);
    w.tick();
    assert!(w.awaiting_successor(1));
    assert!(w.players[&1].connection.inputs.inbox.is_empty());
    w.unregister_player(1);
    assert!(peer.is_closed());

    let _again = join(&mut w, 2, [1; 16]);
    assert!(w.awaiting_successor(2));
    assert_eq!(
        w.players[&2].character.death_cause,
        Some(DeathCause::OutOfWorld)
    );
    assert!(w.players[&2].character.inventory.is_empty());
    assert!(w.private_snapshot(2, &scene(&w, 2)).unwrap().is_none());
    assert!(w.input_for_life(1, 1, 2, input).is_err());
    w.input_for_life(2, 1, 1, input).unwrap();
    w.new_character(2, 1);
    w.tracking_request(2, page(2, old.tracking.request_id, None))
        .unwrap();
    w.input_for_life(2, 1, 2, input).unwrap();
    w.tick();
    let fresh = read(&mut w, 2);
    clean(&fresh);
    assert_eq!((fresh.generation, fresh.tracking.total), (2, 0));
    let p = &w.players[&2];
    assert_eq!(
        (
            p.connection.inputs.received,
            p.connection.inputs.snapshot_seq()
        ),
        (2, 0)
    );
    assert_ne!(
        p.character.inventory.slots[0].as_ref().unwrap().instance,
        Some(tool)
    );
    w.input_for_life(2, 2, 3, PlayerInput::default()).unwrap();
    w.tick();
    assert_eq!(w.players[&2].connection.inputs.snapshot_seq(), 3);
}

#[test]
fn isolated_v29_restores_scores_bag_and_claim_but_no_private_session() {
    let dir = crate::test_dir("r7-c6b1-validation/worlds");
    let path = dir.path().join("world3d.bin");
    let (mut w, _peer) = room(2);
    supply(&mut w);
    accept(&mut w, 1, resident(1));
    deliver(&mut w, resident(1));
    let before = active(&mut w);
    assert_eq!(before.scores.valley_aid, 1);
    let facts = w.frontier_snapshot().unwrap();
    let bag = w.players[&1].character.inventory.clone();
    w.save(&path).unwrap();
    drop(w);
    let bytes = std::fs::read(&path).unwrap();
    assert!(bytes.starts_with(b"DNG3D001"));
    let manifest: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
    assert_eq!(manifest.version, 29);
    let mut w = VoxelWorld::load(&path).unwrap();
    assert_eq!(w.frontier_snapshot().unwrap(), facts);
    let _again = login(&mut w, 1);
    let fresh = read(&mut w, 1);
    clean(&fresh);
    assert_eq!(fresh.scores, before.scores);
    assert_eq!(fresh.tracking.total, 1);
    assert_eq!(fresh.tracking.rows[0].id, resident(0));
    assert_eq!(w.players[&1].character.inventory.slots, bag.slots);
    assert_eq!(w.frontier_snapshot().unwrap(), facts);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}
