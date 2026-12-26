use super::*;

#[test]
fn replayed_inspection_cannot_restore_revoked_boarding_access() {
    let (mut w, _a) = world();
    assemble(&mut w);
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.position = [37.5, 7., 32.2];
    p.character.body.grounded = true;
    let inspect_request = request(&w, 1, VehicleAction::Inspect { id: 1 });
    run(&mut w, inspect_request, true);
    assert_eq!(
        w.players[&1].actions.garage.selection,
        Selection::Inspected(vehicle(&w).id)
    );
    w.players.get_mut(&1).unwrap().character.yaw = std::f32::consts::PI;
    assert!(w.vehicle_cargo(1).is_none());
    w.players.get_mut(&1).unwrap().character.yaw = 0.;
    w.vehicle_command(1, inspect_request);
    assert_eq!(w.players[&1].actions.garage.selection, Selection::Closed);
    assert!(w.vehicle_cargo(1).is_none());

    let board = VehicleAction::Board { target: target(&w) };
    let denied = request(&w, 1, board);
    run(&mut w, denied, false);
    let failure = w.vehicle_result(1).unwrap().clone();
    assert_eq!(failure.message, "请先检查这辆车。");
    w.vehicle_command(
        1,
        VehicleRequest {
            request_id: denied.request_id,
            ..inspect_request
        },
    );
    assert_eq!(w.vehicle_result(1), Some(&failure));
    assert!(w.vehicle_cargo(1).is_none());
    inspect(&mut w, 1, true);
    let retry = request(&w, 1, board);
    run(&mut w, retry, true);
    assert_eq!(vehicle(&w).driver, Some(1));
    assert_eq!(w.players[&1].actions.garage.selection, Selection::Closed);
}

#[test]
fn bad_envelopes_closed_connections_and_unidentified_users_do_not_consume_ids() {
    let (mut w, rx) = world();
    place(&mut w);
    let old = w.vehicle_result(1).cloned();
    let close = request(&w, 1, VehicleAction::Close);
    for invalid in [
        VehicleRequest {
            player_id: 2,
            ..close
        },
        VehicleRequest {
            generation: 2,
            ..close
        },
        VehicleRequest {
            request_id: 0,
            ..close
        },
        VehicleRequest {
            request_id: u64::MAX,
            ..close
        },
        VehicleRequest {
            pitch: f32::NAN,
            ..close
        },
        VehicleRequest {
            action: VehicleAction::Inspect { id: 0 },
            ..close
        },
    ] {
        w.vehicle_command(1, invalid);
        assert_eq!(w.vehicle_result(1).cloned(), old);
        assert!(w.vehicle_cargo(1).is_some());
    }
    w.mode = GameMode::Sandbox;
    w.vehicle_command(1, close);
    assert!(w.vehicle_result(1).is_none());
    w.mode = GameMode::Survival;
    assert_eq!(w.vehicle_result(1).cloned(), old);
    let (tx, _guest) = mpsc::channel(512);
    w.register_player(2, tx).unwrap();
    w.vehicle_command(
        2,
        VehicleRequest {
            player_id: 2,
            ..close
        },
    );
    assert!(w.players[&2].actions.garage.reply.is_none());
    drop(rx);
    w.vehicle_command(1, close);
    assert_eq!(w.players[&1].actions.garage.reply, old);
    assert!(w.vehicle_result(1).is_none());
    assert!(w.vehicle_cargo(1).is_none());
}

#[test]
fn cooldown_container_and_close_without_gaze() {
    let (mut w, _a) = world();
    place(&mut w);
    let seat = Install {
        mount: VehicleSlot::Seat,
        source: 12,
    };
    let too_early = operation(&w, 1, seat);
    w.vehicle_command(1, too_early);
    assert!(!w.vehicle_result(1).unwrap().success);
    w.players.get_mut(&1).unwrap().actions.open_container = Some([26, 7, 30]);
    operate(&mut w, 1, seat, false);
    let mut close = request(&w, 1, VehicleAction::Close);
    close.pitch = 1.5;
    run(&mut w, close, true);
    assert!(w.vehicle_cargo(1).is_none());
    w.players.get_mut(&1).unwrap().actions.open_container = None;
    operate(&mut w, 1, seat, false);
    inspect(&mut w, 1, true);
    operate(&mut w, 1, seat, true);
}

#[test]
fn death_successor_and_relogin_start_without_selection_or_receipt() {
    let (mut w, _a) = world();
    place(&mut w);
    let old = request(&w, 1, VehicleAction::Inspect { id: 1 });
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.end_life(1);
    w.vehicle_command(1, old);
    assert!(w.players[&1].actions.garage.reply.is_none());
    assert_eq!(w.players[&1].actions.garage.selection, Selection::Closed);
    w.new_character(1, 1);
    assert_eq!(w.players[&1].character.life.generation, 2);
    w.players.get_mut(&1).unwrap().character.body.position = FEET;
    w.players.get_mut(&1).unwrap().character.pitch = -0.4;
    w.vehicle_command(1, old);
    assert!(w.vehicle_result(1).is_none());
    assert!(w.vehicle_cargo(1).is_none());
    inspect(&mut w, 1, true);
    assert_eq!(w.vehicle_result(1).unwrap().request_id, 1);
    w.unregister_player(1);
    let _again = login(&mut w, 1, A);
    assert!(w.vehicle_result(1).is_none());
    assert!(w.vehicle_cargo(1).is_none());
    inspect(&mut w, 1, true);
}

#[test]
fn v29_shutdown_restart_then_transfer_and_save_again() {
    let dir = crate::test_dir("r7-c2c2-validation/worlds");
    let path = dir.path().join("world.bin");
    let (mut w, _a) = world();
    w.set_save_path(path.clone());
    let _b = login(&mut w, 2, B);
    assemble(&mut w);
    operate(&mut w, 1, LoadFuel { source: 15 }, true);
    let tool = w.players[&1].character.inventory.slots[0].clone().unwrap();
    let uuid = tool.instance.unwrap().uuid;
    operate(
        &mut w,
        1,
        Deposit {
            from: 0,
            cargo_slot: 8,
            quantity: 1,
        },
        true,
    );
    operate(
        &mut w,
        1,
        Deposit {
            from: 2,
            cargo_slot: 0,
            quantity: 1,
        },
        true,
    );
    let expected = w.frontier_snapshot().unwrap();
    w.unregister_player(1);
    w.unregister_player(2);
    w.checkpoint().unwrap();
    drop(w);
    assert!(std::fs::read(&path)
        .unwrap()
        .starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let mut w = VoxelWorld::load(&path).unwrap();
    assert_eq!(w.frontier_snapshot().unwrap(), expected);
    assert_eq!(w.frontier.energy.loaded_mj(), 60_000_000);
    assert_eq!(vehicle(&w).assembly.fuel_millijoules(), 60_000_000);
    assert_eq!(w.frontier.fleet.tool_owner(&uuid), Some(vehicle(&w).id));
    assert!(w.restored_instances.contains(&uuid));
    let _owner = login(&mut w, 1, A);
    let _reader = login(&mut w, 2, B);
    assert!(w.vehicle_result(1).is_none());
    assert!(w.vehicle_cargo(1).is_none());
    assert!(w.players[&1].character.inventory.slots[0].is_none());
    assert_eq!(
        w.players[&1].character.inventory.slots[2],
        Some(stack(WATER_ID, 1))
    );
    let withdraw = Withdraw {
        cargo_slot: 8,
        target: Some(20),
        quantity: 1,
    };
    operate(&mut w, 2, withdraw, false);
    inspect(&mut w, 2, true);
    let slots = w.vehicle_cargo(2).unwrap().slots.unwrap();
    assert_eq!(slots[8].as_ref(), Some(&tool));
    assert_eq!(slots[0], Some(stack(WATER_ID, 1)));
    let req = operate(&mut w, 2, withdraw, true);
    w.vehicle_command(2, req);
    assert_eq!(
        w.players[&2].character.inventory.slots[20].as_ref(),
        Some(&tool)
    );
    w.save(&path).unwrap();
    drop(w);
    let mut w = VoxelWorld::load(&path).unwrap();
    let _again = login(&mut w, 2, B);
    assert_eq!(w.players[&2].character.inventory.slots[20], Some(tool));
    assert!(vehicle(&w).cargo[8].is_none());
    assert!(w.frontier.fleet.tool_owner(&uuid).is_none());
    assert!(w.restored_instances.contains(&uuid));
}
