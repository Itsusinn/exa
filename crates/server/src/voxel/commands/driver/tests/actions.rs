use super::*;

mod tickets;

#[test]
fn driving_ticks_keep_acknowledgements_and_seat_through_spawn_and_claim_rejections() {
    fn frame(w: &mut VoxelWorld, peer: &mut Peer, seq: u32) -> Snapshot3d {
        w.tick();
        let mut world = None;
        while let Ok(message) = peer.try_recv() {
            if let ServerMessage::World3d(world_frame) = message {
                let snapshot = world_frame.snapshot;
                assert!(world.replace(snapshot).is_none());
            }
        }
        let snapshot = world.unwrap();
        assert_eq!(snapshot.seq, seq);
        assert_eq!(snapshot.body, w.players[&1].character.body);
        let scene = w.public_scene(1, &snapshot.actors).unwrap();
        let car = w.frontier.fleet.all().next().unwrap();
        let row = scene.vehicle(car.id.get()).unwrap();
        assert_eq!(row.target.revision, car.revision);
        assert_eq!(row.speed_mm_s, car.state.speed_mm_s());
        assert_eq!(row.anchor, car.state.pose.position());
        assert_eq!(row.driver.map(|d| d.player_id), car.driver);
        if seq <= 3 {
            assert_eq!(car.driver, Some(1));
            assert_eq!(snapshot.body.position, car.state.pose.driver_feet());
        } else {
            assert_eq!(car.driver, None);
            assert_ne!(snapshot.body.position, car.state.pose.driver_feet());
        }
        snapshot
    }

    let (mut w, mut peer) = world();
    // Only Board is staged. All motion and braking use the live input FIFO.
    board(&mut w, false);
    let generation = w.players[&1].character.life.generation;
    let pedal = PlayerInput {
        forward: 1.,
        ..Default::default()
    };
    for seq in 1..=2 {
        w.input_for_life(1, generation, seq, pedal).unwrap();
    }
    let first = frame(&mut w, &mut peer, 1);
    let speed = w.frontier.fleet.driven_by(1).unwrap().state.speed_mm_s();
    assert!(speed > 0);
    assert!(first.survival.unwrap().needs.near_spawn);
    unchanged(&mut w, |w| w.chat(1, "/spawn".into()).unwrap());
    let ticket = needs(&w, 1, NeedsAction::Claim);
    reject(&mut w, &ticket);
    assert_eq!(w.players[&1].connection.inputs.inbox, [(2, pedal)]);
    let second = frame(&mut w, &mut peer, 2);
    assert_ne!(second.body.position, first.body.position);
    assert!(w.frontier.fleet.driven_by(1).unwrap().state.speed_mm_s() > speed);
    assert!(
        second.log.last().unwrap().text.contains("先下车"),
        "Missing dismount requirement in log"
    );
    let reply = second.survival.unwrap().needs;
    assert_eq!((reply.request_id, reply.claim_in), (1, 0));
    assert!(
        reply.feedback.contains("先下车"),
        "Missing dismount requirement in feedback"
    );
    assert_eq!(second.inventory, first.inventory);

    w.input_for_life(
        1,
        generation,
        3,
        PlayerInput {
            jump: true,
            ..Default::default()
        },
    )
    .unwrap();
    let stopped = frame(&mut w, &mut peer, 3);
    assert_eq!(stopped.body.velocity, [0.; 3]);
    assert_eq!(w.frontier.fleet.driven_by(1).unwrap().state.speed_mm_s(), 0);
    leave(&mut w);
    let spawn = w.spawn_position(1).unwrap();
    assert_ne!(w.players[&1].character.body.position, spawn);
    w.chat(1, "/spawn".into()).unwrap();
    assert_eq!(w.players[&1].character.body.position, spawn);
    w.needs_request(1, ticket.clone());
    assert_eq!(w.players[&1].character.inventory, first.inventory);
    w.needs_request(
        1,
        NeedsRequest {
            request_id: 2,
            ..ticket
        },
    );
    w.input_for_life(1, generation, 4, PlayerInput::default())
        .unwrap();
    let walking = frame(&mut w, &mut peer, 4);
    assert!(
        walking.log.last().unwrap().text.contains("已返回出生点"),
        "Missing return to spawn acknowledgement"
    );
    assert_eq!(walking.inventory.revision, first.inventory.revision + 1);
    let claim = walking.survival.unwrap().needs;
    assert_eq!((claim.request_id, claim.claim_in), (2, 1800));
}

fn needs(w: &VoxelWorld, request_id: u64, action: NeedsAction) -> NeedsRequest {
    let p = &w.players[&1];
    NeedsRequest {
        player_id: 1,
        generation: p.character.life.generation,
        request_id,
        revision: p.character.inventory.revision,
        action,
    }
}

fn craft(w: &VoxelWorld, request_id: u64, action: CraftAction) -> CraftRequest {
    let p = &w.players[&1];
    CraftRequest {
        player_id: 1,
        generation: p.character.life.generation,
        request_id,
        revision: p.character.inventory.revision,
        action,
    }
}

fn planks() -> CraftAction {
    CraftAction::Start {
        recipe_id: "exa:plank_from_oak_log".into(),
        target_slot: None,
    }
}

fn bandage() -> NeedsAction {
    NeedsAction::Bandage {
        part: BodyPart::LeftLeg,
        slot: 8,
        item_id: BANDAGE.into(),
    }
}

fn reject(w: &mut VoxelWorld, request: &NeedsRequest) {
    let craft_before = w.craft_view(1);
    unchanged(w, |w| w.needs_request(1, request.clone()));
    let reply = w.needs_view(&w.players[&1]);
    assert_eq!(reply.request_id, request.request_id);
    assert!(
        reply.feedback.contains("先下车"),
        "Missing dismount requirement for action"
    );
    assert_eq!(w.craft_view(1), craft_before);
}

fn reject_craft(w: &mut VoxelWorld, request: &CraftRequest) {
    let before = w.needs_view(&w.players[&1]);
    unchanged(w, |w| w.craft_request(1, request.clone()));
    let view = w.craft_view(1).unwrap();
    assert_eq!(view.request_id, request.request_id);
    let reply = view.result.unwrap();
    assert_eq!(reply.request_id, request.request_id);
    assert_eq!(reply.status, CraftStatus::Rejected);
    assert!(
        reply.message.contains("先下车"),
        "Missing dismount requirement for crafting"
    );
    assert_eq!(w.needs_view(&w.players[&1]), before);
}

#[test]
fn near_spawn_claim_cannot_supply_a_driver_or_start_the_cooldown() {
    let (mut w, _peer) = world();
    board(&mut w, false);
    let before = w.needs_view(&w.players[&1]);
    assert!(before.near_spawn);
    assert_eq!(before.claim_in, 0);
    let bag = w.players[&1].character.inventory.clone();
    let ticket = needs(&w, 1, NeedsAction::Claim);
    w.needs_request(1, ticket.clone());
    let denied = w.needs_view(&w.players[&1]);
    assert_eq!(
        denied.claim_in,
        0,
        "reply={}, stock={:?}",
        denied.feedback,
        &w.players[&1].character.inventory.slots[1..=2]
    );
    assert_eq!(denied.request_id, 1);
    assert!(
        denied.feedback.contains("先下车"),
        "Missing dismount requirement for supplies"
    );
    assert_eq!(w.players[&1].character.inventory, bag);
    assert!(!w.survival_dirty);
    leave(&mut w);
    w.needs_request(1, ticket.clone());
    assert_eq!(w.players[&1].character.inventory, bag);
    assert_eq!(w.players[&1].actions.needs_reply, (1, denied.feedback));
    w.needs_request(
        1,
        NeedsRequest {
            request_id: 2,
            ..ticket
        },
    );
    let p = &w.players[&1];
    assert_eq!(w.needs_view(p).claim_in, 1800);
    assert_eq!(p.character.inventory.revision, bag.revision + 1);
    for (slot, quantity) in [(1, 3), (2, 3), (8, 4)] {
        assert_eq!(
            p.character.inventory.slots[slot].as_ref().unwrap().quantity,
            quantity
        );
    }
    assert!(w.survival_dirty);
}

#[test]
fn seated_gather_cannot_drink_or_reserve_a_patch() {
    for expected in [WATER, LEAVES] {
        let (mut w, _peer) = world();
        for _ in 0..90 {
            w.players.get_mut(&1).unwrap().character.needs.tick(false);
        }
        board(&mut w, false);
        let target = [35, 8, 28];
        w.terrain.set(target, expected);
        let p = &w.players[&1];
        let water = w.needs_view(p).water;
        assert!(water < 10000);
        // This really is a visible first surface above the chassis.
        let hit = w
            .frontier
            .with_interaction(w.mode, 1, p.character.body.position, |view| {
                view.gather_target(&w.terrain, p.character.body.position, 0., 0.)
            })
            .flatten();
        assert_eq!(hit, Some((target, expected)));
        let ticket = needs(
            &w,
            1,
            NeedsAction::Gather {
                target,
                expected,
                yaw: 0.,
                pitch: 0.,
            },
        );
        reject(&mut w, &ticket);
        leave(&mut w);
        // Stage the pedestrian a step in front of the parked car, facing the same surface.
        w.players.get_mut(&1).unwrap().character.body.position = [35.5, 7., 29.5];
        unchanged(&mut w, |w| w.needs_request(1, ticket.clone()));
        w.needs_request(
            1,
            NeedsRequest {
                request_id: 2,
                ..ticket
            },
        );
        let p = &w.players[&1];
        let view = w.needs_view(p);
        assert_eq!(view.request_id, 2);
        if expected == WATER {
            assert_eq!(view.water, 10000);
            assert!(w.survival.patches.is_empty());
        } else {
            assert_eq!(view.water, water);
            assert_eq!(view.forage_in, 300);
            assert_eq!(w.survival.patches.get(&[4, 3]), Some(&w.clock));
            assert!(p
                .character
                .inventory
                .iter()
                .any(|i| i.item_id == BERRIES && i.quantity == 1));
        }
    }
}

#[test]
fn seat_blocks_every_start_at_rest_and_in_motion_regardless_of_ground_contact() {
    for moving in [false, true] {
        let (mut w, _peer) = world();
        w.players
            .get_mut(&1)
            .unwrap()
            .hurt(injury::Damage::Enemy(GameMode::Survival));
        board(&mut w, moving);
        for (i, grounded) in [true, false].into_iter().enumerate() {
            w.players.get_mut(&1).unwrap().character.body.grounded = grounded;
            for action in [
                NeedsAction::Claim,
                NeedsAction::Gather {
                    target: [35, 8, 28],
                    expected: WATER,
                    yaw: 0.,
                    pitch: 0.,
                },
                NeedsAction::Gather {
                    target: [35, 8, 28],
                    expected: LEAVES,
                    yaw: 0.,
                    pitch: 0.,
                },
                NeedsAction::StartRest,
                bandage(),
            ] {
                let ticket = needs(&w, w.players[&1].actions.needs_reply.0 + 1, action);
                reject(&mut w, &ticket);
            }
            let ticket = craft(&w, i as u64 + 1, planks());
            reject_craft(&mut w, &ticket);
        }
    }
}

#[test]
fn carried_food_water_and_one_profession_remain_available() {
    let (mut w, _peer) = world();
    for _ in 0..90 {
        w.players.get_mut(&1).unwrap().character.needs.tick(false);
    }
    board(&mut w, true);
    let initial = w.needs_view(&w.players[&1]);
    assert!(initial.food < 10000 && initial.water < 10000);
    let before = scene(&w).unwrap();
    for (slot, item) in [(1, RATION), (2, DRINK)] {
        let ticket = needs(
            &w,
            u64::from(slot),
            NeedsAction::Use {
                slot,
                item_id: item.into(),
            },
        );
        let revision = ticket.revision;
        w.needs_request(1, ticket.clone());
        let p = &w.players[&1];
        assert!(
            p.actions.needs_reply.1.contains("已使用"),
            "Missing consumption receipt"
        );
        assert_eq!(
            p.character.inventory.slots[usize::from(slot)]
                .as_ref()
                .unwrap()
                .quantity,
            1
        );
        assert_eq!(p.character.inventory.revision, revision + 1);
        unchanged(&mut w, |w| w.needs_request(1, ticket));
    }
    let after = w.needs_view(&w.players[&1]);
    assert_eq!((after.food, after.water), (10000, 10000));
    w.craft_request(
        1,
        craft(
            &w,
            1,
            CraftAction::SelectProfession {
                profession: Profession::Medic,
            },
        ),
    );
    assert_eq!(
        w.craft_view(1).unwrap().result.unwrap().status,
        CraftStatus::Success
    );
    w.craft_request(
        1,
        craft(
            &w,
            2,
            CraftAction::SelectProfession {
                profession: Profession::Carpenter,
            },
        ),
    );
    assert_eq!(
        w.craft_view(1).unwrap().result.unwrap().status,
        CraftStatus::Rejected
    );
    assert_eq!(
        w.players[&1].character.progression.profession(),
        Some(Profession::Medic)
    );
    assert_eq!(scene(&w).unwrap(), before);
}
