use super::*;

#[test]
fn held_pump_cannot_be_built_reconfigured_or_refunded_from_a_seat() {
    let (mut w, car, _rx) = world(CAR, 0.);
    hold(&mut w, PUMP_ITEM, 2);
    let wall = [-1, 16, -4];
    w.terrain.set(wall, STONE);
    let place = |w: &VoxelWorld| {
        let (yaw, pitch) = aim(w, [-0.5, 16.5, -3.5]);
        let hit = w.equipment_target(1, &w.players[&1], yaw, pitch).unwrap();
        assert_eq!((hit.position, hit.normal), (wall, [0, 0, 1]));
        EquipmentCommand::Place {
            target: wall,
            yaw,
            pitch,
            kind: EquipmentKind::Pump,
            axis: 0,
            tank_size: None,
            column_design: None,
            inventory_revision: 0,
            slot: 0,
        }
    };
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.grounded = true;
    p.start_rest(1).unwrap();
    let build = place(&w);
    reject(&mut w, build, DENIED);
    w.players.get_mut(&1).unwrap().cancel_rest(1).unwrap();
    leave(&mut w, car, WALK);
    let build = place(&w);
    commit(&mut w, build);
    assert_eq!(w.terrain.equipment[&1].origin, [-1, 16, -3]);
    assert_eq!(
        w.players[&1].character.inventory.slots[0]
            .as_ref()
            .unwrap()
            .quantity,
        1
    );
    w.tick += 6;
    board(&mut w, car);

    let configure = |w: &VoxelWorld| {
        let (yaw, pitch) = sight(w, 1, [-0.5, 16.5, -2.5]);
        EquipmentCommand::Configure {
            id: 1,
            revision: 1,
            yaw,
            pitch,
            enabled: true,
            opening: 0.4,
            pump_reversed: true,
        }
    };
    let control = configure(&w);
    reject(&mut w, control, DENIED);
    leave(&mut w, car, WALK);
    let control = configure(&w);
    commit(&mut w, control);
    assert!(w.terrain.equipment[&1].pump_reversed);
    w.tick += 6;
    board(&mut w, car);

    let remove = |w: &VoxelWorld| {
        let (yaw, pitch) = sight(w, 1, [-0.5, 16.5, -2.5]);
        EquipmentCommand::Remove {
            id: 1,
            revision: 2,
            yaw,
            pitch,
            inventory_revision: 1,
        }
    };
    let dismantle = remove(&w);
    reject(&mut w, dismantle, DENIED);
    leave(&mut w, car, WALK);
    let dismantle = remove(&w);
    commit(&mut w, dismantle);
    assert!(w.terrain.equipment.is_empty());
    assert_eq!(
        w.players[&1].character.inventory.slots[0]
            .as_ref()
            .unwrap()
            .quantity,
        2
    );
}

#[test]
fn seated_unit_request_is_cached_across_exit_then_new_control_and_thermal_succeed() {
    let (mut w, car, _rx) = world(CAR, 0.);
    seed(&mut w, EquipmentKind::Condenser, [-2, 15, -6]);
    let (yaw, pitch) = sight(&w, 1, [-0.5, 16.65, -3.25]);
    let unit = |request_id, enabled| EquipmentCommand::SetUnitEnabled {
        request_id,
        id: 1,
        revision: 0,
        yaw,
        pitch,
        enabled,
    };
    reject(&mut w, unit(0, true), "无效单元请求编号。");
    assert!(w.players[&1].connection.unit_request.is_none());
    unchanged(&mut w, |w| {
        w.equipment_command(1, unit(2, true));
        assert!(
            !w.terrain.equipment[&1].unit_enabled,
            "driver enabled a visible unit"
        );
    });
    assert!(
        w.players[&1].actions.container_error == DENIED,
        "Wrong seated action rejection"
    );
    assert_eq!(w.industry.revision(), 0);
    assert_eq!(w.players[&1].actions.edit_after, 0);
    let cached = Some((unit(2, true), Some(DENIED.to_owned())));
    assert_eq!(w.players[&1].connection.unit_request, cached);
    reject(&mut w, unit(2, false), "单元请求编号重复且内容不同。");
    reject(&mut w, unit(1, true), "单元控制请求已过期。");
    let settings = ThermalSettings {
        duty_fraction: 0.25,
        ..Default::default()
    };
    let thermal = |revision| EquipmentCommand::ConfigureThermal {
        id: 1,
        revision,
        yaw,
        pitch,
        settings: settings.clone(),
    };
    reject(&mut w, thermal(0), DENIED);
    assert_eq!(w.players[&1].connection.unit_request, cached);
    leave(&mut w, car, WALK);
    reject(&mut w, unit(2, true), DENIED);
    commit(&mut w, unit(3, true));
    assert!(w.terrain.equipment[&1].unit_enabled);
    board(&mut w, car);
    // The successful ticket is replayed even while seated and on cooldown.
    reject(&mut w, unit(3, true), "");
    leave(&mut w, car, WALK);
    w.tick += 6;
    commit(&mut w, thermal(1));
    assert_eq!(w.terrain.equipment[&1].thermal.as_ref(), Some(&settings));
}

#[test]
fn seated_assembly_inspection_still_produces_a_private_live_report() {
    let (mut w, _car, mut rx) = world(CAR, 0.);
    let mut peer = login(&mut w, 2, [3., 15., 3.]);
    while rx.try_recv().is_ok() {}
    seed(&mut w, EquipmentKind::HeatExchanger, [-1, 16, -6]);
    let (yaw, pitch) = sight(&w, 1, [-0.5, 16.5, -3.5]);
    unchanged(&mut w, |w| {
        w.equipment_command(
            1,
            EquipmentCommand::CheckAssembly {
                request_id: 1,
                id: 1,
                revision: 0,
                yaw,
                pitch,
            },
        )
    });
    let ServerMessage::AssemblyReport(report) = rx.try_recv().unwrap() else {
        panic!("missing assembly report")
    };
    assert!(report.valid());
    assert_eq!(report.status, AssemblyStatus::Incomplete);
    assert_eq!(report.lines.len(), 4);
    assert_eq!(
        w.players[&1].connection.assembly_report.as_ref(),
        Some(&report)
    );
    assert!(peer.try_recv().is_err());
    assert!(w.players[&2].connection.assembly_report.is_none());
}
