use super::*;

#[test]
fn untrusted_envelopes_cannot_advance_or_replace_either_private_reply() {
    let (mut w, _peer) = world();
    let _other = login(&mut w, 2);
    board(&mut w, false);
    let first = needs(&w, 1, NeedsAction::Claim);
    let start = craft(&w, 1, planks());
    reject(&mut w, &first);
    reject_craft(&mut w, &start);
    let views = |w: &VoxelWorld| {
        [1, 2].map(|id| {
            (
                w.needs_view(&w.players[&id]),
                w.craft_view(id),
                w.player_log(&w.players[&id]),
            )
        })
    };
    let replies = views(&w);
    assert_eq!(replies[1].0.request_id, 0);
    assert!(replies[1].0.feedback.is_empty());
    assert_eq!(replies[1].1.as_ref().unwrap().request_id, 0);
    let other_inventory = w.players[&2].character.inventory.clone();
    // A different action with the same ticket would replace the feedback if processed.
    for (sender, owner, generation, seq) in [
        (2, 1, 1, 99),
        (1, 2, 1, 99),
        (1, 1, 2, 99),
        (1, 1, 0, 99),
        (1, 1, 1, 0),
        (1, 1, 1, u64::MAX),
        (1, 1, 1, 1),
    ] {
        unchanged(&mut w, |w| {
            w.needs_request(
                sender,
                NeedsRequest {
                    player_id: owner,
                    generation,
                    request_id: seq,
                    action: NeedsAction::CancelRest { action_id: 1 },
                    ..first.clone()
                },
            );
            w.craft_request(
                sender,
                CraftRequest {
                    player_id: owner,
                    generation,
                    request_id: seq,
                    action: CraftAction::SelectProfession {
                        profession: Profession::Medic,
                    },
                    ..start.clone()
                },
            );
        });
        assert_eq!(views(&w), replies);
        assert_eq!(w.players[&2].character.inventory, other_inventory);
    }
    w.craft_request(
        1,
        CraftRequest {
            request_id: 99,
            revision: u64::MAX,
            ..start.clone()
        },
    );
    assert_eq!(views(&w), replies);
    w.craft_request(
        1,
        CraftRequest {
            request_id: 2,
            revision: start.revision + 1,
            ..start
        },
    );
    let stale = w.craft_view(1).unwrap().result.unwrap();
    assert_eq!((stale.request_id, stale.status), (2, CraftStatus::Rejected));
    assert!(
        stale.message.contains("背包已变化"),
        "Missing inventory revision warning"
    );
    w.needs_request(
        2,
        NeedsRequest {
            player_id: 2,
            revision: w.players[&2].character.inventory.revision,
            ..first
        },
    );
    assert_eq!(w.needs_view(&w.players[&2]).claim_in, 1800);
    assert_eq!(w.needs_view(&w.players[&1]), replies[0].0);
}

#[test]
fn previous_life_tickets_do_not_poison_the_successors_first_rest_or_craft() {
    let (mut w, _peer) = world();
    let old_rest = needs(&w, 90, NeedsAction::StartRest);
    let old_craft = craft(&w, 91, planks());
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.end_life(1);
    w.new_character(1, 1);
    assert_eq!(w.players[&1].character.life.generation, 2);
    board(&mut w, false);
    let before = (w.needs_view(&w.players[&1]), w.craft_view(1));
    unchanged(&mut w, |w| {
        w.needs_request(1, old_rest);
        w.craft_request(1, old_craft);
    });
    assert_eq!((w.needs_view(&w.players[&1]), w.craft_view(1)), before);
    let rest = needs(&w, 1, NeedsAction::StartRest);
    let start = craft(&w, 1, planks());
    reject(&mut w, &rest);
    reject_craft(&mut w, &start);
    leave(&mut w);
    unchanged(&mut w, |w| w.needs_request(1, rest.clone()));
    w.needs_request(
        1,
        NeedsRequest {
            request_id: 2,
            ..rest
        },
    );
    assert_eq!(w.needs_view(&w.players[&1]).rest.unwrap().action_id, 2);
}

#[test]
fn fatal_life_cannot_consume_tickets_before_resolution() {
    let (mut w, _peer) = world();
    board(&mut w, false);
    let p = w.players.get_mut(&1).unwrap();
    p.hurt(injury::Damage::OutOfWorld);
    assert_eq!(p.life_phase(), LifePhase::Fatal);
    let bag = p.character.inventory.clone();
    let before = (w.needs_view(&w.players[&1]), w.craft_view(1));
    w.needs_request(1, needs(&w, 1, NeedsAction::Claim));
    w.craft_request(1, craft(&w, 1, planks()));
    assert_eq!((w.needs_view(&w.players[&1]), w.craft_view(1)), before);
    assert_eq!(w.players[&1].character.inventory, bag);
}

#[test]
fn only_fresh_starts_work_after_safe_leave() {
    let (mut w, _peer) = world();
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::Enemy(GameMode::Survival));
    board(&mut w, false);
    let dress = needs(&w, 1, bandage());
    let start = craft(&w, 1, planks());
    reject(&mut w, &dress);
    reject_craft(&mut w, &start);
    leave(&mut w);
    let replies = (w.needs_view(&w.players[&1]), w.craft_view(1));
    unchanged(&mut w, |w| {
        w.needs_request(1, dress.clone());
        w.craft_request(1, start.clone());
    });
    assert_eq!((w.needs_view(&w.players[&1]), w.craft_view(1)), replies);
    w.needs_request(
        1,
        NeedsRequest {
            request_id: 2,
            ..dress
        },
    );
    assert_eq!(w.needs_view(&w.players[&1]).dressing.unwrap().action_id, 2);
    w.needs_request(1, needs(&w, 3, NeedsAction::CancelBandage { action_id: 2 }));
    w.craft_request(
        1,
        CraftRequest {
            request_id: 2,
            ..start
        },
    );
    assert_eq!(w.craft_view(1).unwrap().active.unwrap().action_id, 2);
}

#[test]
fn spawn_cannot_interrupt_actions_but_owner_can_cancel_matching_ids() {
    // Simulate leftover actions by staging Board after each real start.
    for (action, cancel) in [
        (
            NeedsAction::StartRest,
            NeedsAction::CancelRest { action_id: 1 },
        ),
        (bandage(), NeedsAction::CancelBandage { action_id: 1 }),
    ] {
        let (mut w, _peer) = world();
        w.players
            .get_mut(&1)
            .unwrap()
            .hurt(injury::Damage::Enemy(GameMode::Survival));
        let bag = w.players[&1].character.inventory.clone();
        w.needs_request(1, needs(&w, 1, action));
        let original = w.needs_view(&w.players[&1]);
        assert!(original.rest.is_some() ^ original.dressing.is_some());
        board(&mut w, false);
        unchanged(&mut w, |w| w.chat(1, "/spawn".into()).unwrap());
        assert_eq!(w.players[&1].actions.needs_reply, (1, original.feedback));
        let wrong = if original.rest.is_some() {
            NeedsAction::CancelRest { action_id: 2 }
        } else {
            NeedsAction::CancelBandage { action_id: 2 }
        };
        unchanged(&mut w, |w| w.needs_request(1, needs(w, 2, wrong)));
        assert!(
            w.players[&1].actions.needs_reply.1.contains("已结束"),
            "Missing ended action notice"
        );
        w.needs_request(1, needs(&w, 3, cancel));
        let p = &w.players[&1];
        assert!(p.actions.rest().is_none() && p.actions.dressing().is_none());
        assert_eq!(p.character.inventory, bag);
    }

    let (mut w, _peer) = world();
    let bag = w.players[&1].character.inventory.clone();
    w.craft_request(1, craft(&w, 1, planks()));
    assert_eq!(w.craft_view(1).unwrap().active.unwrap().action_id, 1);
    board(&mut w, false);
    let before = w.craft_view(1);
    unchanged(&mut w, |w| w.chat(1, "/spawn".into()).unwrap());
    assert_eq!(w.craft_view(1), before);
    unchanged(&mut w, |w| {
        w.craft_request(1, craft(w, 2, CraftAction::Cancel { action_id: 2 }))
    });
    assert_eq!(
        w.craft_view(1).unwrap().result.unwrap().status,
        CraftStatus::Rejected
    );
    w.craft_request(1, craft(&w, 3, CraftAction::Cancel { action_id: 1 }));
    let after = w.craft_view(1).unwrap();
    assert!(after.active.is_none());
    assert_eq!(after.result.unwrap().status, CraftStatus::Interrupted);
    assert_eq!(w.players[&1].character.inventory, bag);
}
