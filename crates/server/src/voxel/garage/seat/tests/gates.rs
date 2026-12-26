use super::*;

fn deny_board(w: &mut VoxelWorld) {
    let req = board(w);
    reject(w, req);
}

#[test]
fn inspect_is_explicit_same_car_and_revocable_even_after_service() {
    let (mut w, _rx) = world();
    deny_board(&mut w);
    inspect(&mut w, 1);
    let mut wrong = board(&w);
    wrong.action = VehicleAction::Board {
        target: VehicleTarget {
            id: 2,
            ..target(&w)
        },
    };
    reject(&mut w, wrong);
    let close = request(&w, 1, VehicleAction::Close);
    w.vehicle_command(1, close);
    deny_board(&mut w);
    inspect(&mut w, 1);
    w.players.get_mut(&1).unwrap().character.yaw = std::f32::consts::PI;
    assert!(w.vehicle_cargo(1).is_none());
    w.players.get_mut(&1).unwrap().character.yaw = 0.;
    deny_board(&mut w);

    // Placement and service select a car for maintenance too. Neither
    // gives the explicit inspection required to enter the driver's seat.
    let (mut w, _rx) = world();
    w.frontier.fleet = fleet::Fleet::default();
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.position[2] = 33.5;
    for (i, part) in [
        exa_model::vehicle::VehiclePart::Frame,
        VehicleSlot::FrontAxle.part(),
        VehicleSlot::RearAxle.part(),
        VehicleSlot::Seat.part(),
    ]
    .into_iter()
    .enumerate()
    {
        p.character.inventory.slots[9 + i] = Some(InventoryEntry {
            item_id: part.item_id().into(),
            quantity: 1,
            instance: None,
        });
    }
    let mut place = request(
        &w,
        1,
        VehicleAction::PlaceFrame {
            ground: [37, 6, 30],
            source: 9,
            inventory_revision: w.players[&1].character.inventory.revision,
        },
    );
    place.pitch = -(exa_simulation::EYE_HEIGHT / 3.).atan();
    w.vehicle_command(1, place);
    assert!(w.vehicle_result(1).unwrap().success);
    for (i, mount) in [
        VehicleSlot::FrontAxle,
        VehicleSlot::RearAxle,
        VehicleSlot::Seat,
    ]
    .into_iter()
    .enumerate()
    {
        w.tick += 6;
        let req = request(
            &w,
            1,
            VehicleAction::Operate {
                target: target(&w),
                inventory_revision: w.players[&1].character.inventory.revision,
                operation: exa_protocol::vehicle::VehicleOperation::Install {
                    mount,
                    source: 10 + i as u8,
                },
            },
        );
        w.vehicle_command(1, req);
        assert!(w.vehicle_result(1).unwrap().success);
    }
    w.tick += 6;
    w.players.get_mut(&1).unwrap().character.body.position = DOOR;
    assert!(car(&w).assembly.check_pedal().is_ok());
    deny_board(&mut w);
    inspect(&mut w, 1);
    let req = board(&w);
    switch(&mut w, req);
}

#[test]
fn revalidate_revision_ray_dry_ground_and_full_corridor_at_commit() {
    let (mut w, _rx) = world();
    inspect(&mut w, 1);
    queue(&mut w, 1, PlayerInput::default());
    let old = board(&w);
    let mut assembly = car(&w).assembly;
    assembly.impact(VehicleSlot::RearAxle, 3000).unwrap();
    stage(&mut w, Change::Service(assembly));
    reject(&mut w, old);
    let mut miss = board(&w);
    miss.yaw = std::f32::consts::PI;
    reject(&mut w, miss);
    w.players.get_mut(&1).unwrap().character.body.position[2] = 33.5;
    assert!(w.vehicle_cargo(1).is_some());
    deny_board(&mut w);
    w.players.get_mut(&1).unwrap().character.body.position = DOOR;
    let h = w.spawn_test_npc(3, [37.5, 7., 31.8]);
    deny_board(&mut w);
    w.npcs.update(h, |n| n.body.position = [37.5, 7., 32.65]);
    assert!(w.vehicle_cargo(1).is_some());
    deny_board(&mut w);
    w.npcs.despawn(h);
    w.terrain.set([37, 7, 32], WATER);
    deny_board(&mut w);
    w.terrain.set([37, 7, 32], AIR);
    // The diagonal transfer crosses a third actor clear of both end
    // positions, the vehicle body and the line of sight.
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.position = [38.8, 7., 31.8];
    p.character.yaw = -std::f32::consts::FRAC_PI_4;
    let h = w.spawn_test_npc(4, [38.85, 7., 30.5]);
    assert!(w.vehicle_cargo(1).is_some());
    deny_board(&mut w);
    w.npcs.despawn(h);
    let req = board(&w);
    switch(&mut w, req);
}

#[test]
fn two_inspectors_race_only_the_seated_owner_can_leave() {
    let (mut w, _a) = world();
    let _b = login(&mut w, 2);
    let other = w.players.get_mut(&2).unwrap();
    other.character.body.position = [37.5, 7., 28.8];
    other.character.yaw = std::f32::consts::PI;
    other.character.pitch = -0.4;
    inspect(&mut w, 1);
    inspect(&mut w, 2);
    queue(&mut w, 2, PlayerInput::default());
    let stale = request(&w, 2, board(&w).action);
    let req = board(&w);
    switch(&mut w, req);
    reject(&mut w, stale);
    for action in [board(&w).action, LEAVE] {
        let req = request(&w, 2, action);
        reject(&mut w, req);
    }
    assert_eq!(w.players[&2].connection.inputs.inbox.len(), 1);
    assert!(w.vehicle_cargo(2).is_none());
    assert!(w.vehicle_result(1).unwrap().success);
    let wrong = request(&w, 1, VehicleAction::Leave { id: 2 });
    reject(&mut w, wrong);
    let seat = w.players[&1].character.body.position;
    w.players.get_mut(&1).unwrap().character.body.position = DOOR;
    let req = request(&w, 1, LEAVE);
    reject(&mut w, req);
    w.players.get_mut(&1).unwrap().character.body.position = seat;
    let req = request(&w, 1, LEAVE);
    switch(&mut w, req);
}

#[test]
fn authenticated_generation_unique_profile_and_living_roster_on_both_edges() {
    let (mut w, _rx) = world();
    let _peer = login(&mut w, 2);
    inspect(&mut w, 1);
    for entering in [true, false] {
        let action = if entering { board(&w).action } else { LEAVE };
        queue(&mut w, 1, PlayerInput::default());
        let req = request(&w, 1, action);
        let previous = w.vehicle_result(1).cloned();
        w.vehicle_command(2, req);
        assert!(w.vehicle_result(2).is_none());
        w.vehicle_command(
            1,
            VehicleRequest {
                generation: 2,
                ..req
            },
        );
        w.players.get_mut(&1).unwrap().character.hp = 0;
        w.vehicle_command(1, req);
        w.players.get_mut(&1).unwrap().character.hp = 100;
        assert_eq!(w.vehicle_result(1), previous.as_ref());
        assert_eq!(w.players[&1].connection.inputs.inbox.len(), 1);
        for uuid in [[0; 16], [8; 16], [70; 16]] {
            w.players.get_mut(&1).unwrap().profile.uuid = Some(uuid);
            let req = request(&w, 1, action);
            reject(&mut w, req);
        }
        let p = w.players.get_mut(&1).unwrap();
        p.profile.uuid = Some([7; 16]);
        p.character.life.generation = 2;
        let wrong_life = request(&w, 1, action);
        reject(&mut w, wrong_life);
        let p = w.players.get_mut(&1).unwrap();
        p.character.life.generation = 1;
        p.character.death_cause = Some(DeathCause::Combat);
        let invalid = request(&w, 1, action);
        reject(&mut w, invalid);
        w.players.get_mut(&1).unwrap().character.death_cause = None;
        let valid = request(&w, 1, action);
        switch(&mut w, valid);
    }
}

#[test]
fn waiting_successor_and_delayed_old_ticket_never_take_the_seat() {
    let (mut w, _rx) = world();
    inspect(&mut w, 1);
    let old = board(&w);
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.end_life(1);
    assert!(w.awaiting_successor(1));
    w.vehicle_command(1, old);
    assert!(w.players[&1].actions.garage.reply.is_none());
    w.new_character(1, 1);
    assert_eq!(w.players[&1].character.life.generation, 2);
    w.vehicle_command(1, old);
    assert!(w.vehicle_result(1).is_none());
    assert_eq!(car(&w).driver, None);
}

#[test]
fn no_delayed_intent_or_busy_action_can_be_carried_aboard() {
    let (mut w, _rx) = world();
    inspect(&mut w, 1);
    queue(&mut w, 1, PlayerInput::default());
    w.players.get_mut(&1).unwrap().actions.edit_after = w.tick + 1;
    deny_board(&mut w);
    w.tick += 1;
    w.players.get_mut(&1).unwrap().actions.open_container = Some([26, 7, 30]);
    deny_board(&mut w);
    let p = w.players.get_mut(&1).unwrap();
    p.actions.open_container = None;
    p.character.body.grounded = false;
    deny_board(&mut w);
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.grounded = true;
    p.actions.flying = true;
    deny_board(&mut w);
    let p = w.players.get_mut(&1).unwrap();
    p.actions.flying = false;
    p.actions.teleport = Some([25.5, 7., 42.5]);
    deny_board(&mut w);
    let p = w.players.get_mut(&1).unwrap();
    p.actions.teleport = None;
    p.connection.pipe_reply = Some(PipeRouteReply {
        request_id: 8,
        stage: PipeRouteStage::Started,
        anchor: Some(PipeAnchor {
            id: 3,
            revision: 1,
            port: 0,
        }),
        message: String::new(),
    });
    deny_board(&mut w);
    let p = w.players.get_mut(&1).unwrap();
    p.connection.pipe_reply = None;
    p.start_rest(7).unwrap();
    deny_board(&mut w);
    let p = w.players.get_mut(&1).unwrap();
    p.cancel_rest(7).unwrap();
    p.character.injuries.wounds[BodyPart::LeftLeg as usize].bleeding = 1;
    p.start_dressing(
        8,
        p.character.inventory.revision,
        BodyPart::LeftLeg,
        8,
        BANDAGE,
    )
    .unwrap();
    deny_board(&mut w);
    let p = w.players.get_mut(&1).unwrap();
    assert!(p.actions.dressing().is_some());
    p.interrupt_dressing("test interruption");
    p.character.inventory.slots[9] = Some(InventoryEntry {
        item_id: "exa:wood".into(),
        quantity: 1,
        instance: None,
    });
    let revision = p.character.inventory.revision;
    w.craft_request(
        1,
        CraftRequest {
            player_id: 1,
            generation: 1,
            request_id: 1,
            revision,
            action: CraftAction::Start {
                recipe_id: "exa:plank_from_oak_log".into(),
                target_slot: None,
            },
        },
    );
    assert!(w.players[&1].actions.craft().is_some());
    deny_board(&mut w);
    assert!(w.players[&1].actions.craft().is_some());
}

#[test]
fn missing_or_broken_axle_blocks_boarding_but_not_emergency_exit() {
    let (mut w, mut rx) = world();
    let slot = VehicleSlot::FrontAxle;
    let complete = car(&w).assembly;
    let mut missing = complete;
    missing.remove(car(&w).service_context(), slot).unwrap();
    stage(&mut w, Change::Service(missing));
    inspect(&mut w, 1);
    deny_board(&mut w);
    let mut broken = complete;
    broken.impact(slot, 12_000).unwrap();
    stage(&mut w, Change::Service(broken));
    deny_board(&mut w);
    let mut worn = complete;
    worn.impact(slot, 11_000).unwrap();
    stage(&mut w, Change::Service(worn));
    let req = board(&w);
    switch(&mut w, req);
    // The nose starts 1.4 m short of this riser. Pedal until impact.
    w.terrain.set([37, 7, 27], STONE);
    for _ in 0..30 {
        queue(
            &mut w,
            1,
            PlayerInput {
                forward: 1.,
                ..Default::default()
            },
        );
        w.tick();
        while rx.try_recv().is_ok() {}
        if car(&w).state.speed_mm_s() == 0 {
            break;
        }
    }
    assert!(w.take_survival_dirty());
    assert_eq!(car(&w).state.speed_mm_s(), 0);
    assert_eq!(car(&w).assembly.durability(slot), Some(0));
    let req = request(&w, 1, LEAVE);
    switch(&mut w, req);
}

#[test]
fn no_exit_does_not_fall_back_to_spawn_or_consume_the_input() {
    let (mut w, _rx) = world();
    inspect(&mut w, 1);
    let req = board(&w);
    switch(&mut w, req);
    queue(&mut w, 1, PlayerInput::default());
    let mut blockers = Vec::new();
    for i in 0..4 {
        let at = exit(&w).unwrap();
        blockers.push(w.spawn_test_npc(i + 10, at));
    }
    assert_eq!(exit(&w), Err(Blocked::NoExit));
    let req = request(&w, 1, LEAVE);
    reject(&mut w, req);
    w.npcs.despawn(blockers.pop().unwrap());
    w.vehicle_command(1, req);
    assert!(!w.vehicle_result(1).unwrap().success);
    assert_eq!(w.players[&1].connection.inputs.inbox.len(), 1);
    let retry = request(&w, 1, LEAVE);
    switch(&mut w, retry);
}

#[test]
fn reserve_one_drive_then_one_leave_revision() {
    let (mut w, _rx) = world();
    inspect(&mut w, 1);
    for remaining in 0..=3 {
        let mut snapshot = w.frontier.fleet.snapshot();
        snapshot.vehicles[0].revision = MAX_REVISION - remaining;
        w.frontier.fleet = fleet::Fleet::restore(snapshot, &w.terrain, |_| false).unwrap();
        if remaining < 3 {
            deny_board(&mut w);
        }
    }
    let req = board(&w);
    switch(&mut w, req);
    queue(
        &mut w,
        1,
        PlayerInput {
            forward: 1.,
            ..Default::default()
        },
    );
    w.tick();
    assert_eq!(car(&w).revision, MAX_REVISION - 1);
    assert_ne!(car(&w).state.pose.position(), PARK);
    assert_eq!(car(&w).state.speed_mm_s(), 0);
    let req = request(&w, 1, LEAVE);
    switch(&mut w, req);
    assert_eq!(car(&w).revision, MAX_REVISION);
}
