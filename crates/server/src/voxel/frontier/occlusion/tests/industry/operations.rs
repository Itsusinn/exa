use super::*;

#[test]
fn the_driver_can_operate_above_their_own_chassis_but_not_through_it() {
    let (mut w, _rx) = world(GameMode::Sandbox);
    seed(&mut w, EquipmentKind::Condenser, [-2, 15, -6]);
    let car = park(&mut w, [-0.5, 15., -1.5], 0.);
    install(&mut w, car);
    change(&mut w, car, Change::Board(1));
    let pose = w.frontier.fleet.get(car).unwrap().state.pose;
    w.players.get_mut(&1).unwrap().character.body.position = pose.driver_feet();
    let control = |w: &VoxelWorld, request_id, height| {
        let (yaw, pitch) = sight(w, 1, [-0.5, height, -3.25]);
        EquipmentCommand::SetUnitEnabled {
            request_id,
            id: 1,
            revision: 0,
            yaw,
            pitch,
            enabled: true,
        }
    };
    let low = control(&w, 1, 15.35);
    deny(&mut w, low, HIDDEN);
    let high = control(&w, 2, 16.65);
    accept(&mut w, high);
    assert!(w.terrain.equipment[&1].unit_enabled);
}

#[test]
fn only_the_seated_driver_intercepts_unit_and_thermal_controls_above_the_frame() {
    let (mut w, _rx) = world(GameMode::Sandbox);
    seed(&mut w, EquipmentKind::Condenser, [-2, 15, -6]);
    let car = park(&mut w, [-0.5, 15., -1.5], FRAC_PI_2);
    install(&mut w, car);
    let (yaw, pitch) = sight(&w, 1, [-0.5, 15. + EYE_HEIGHT, -3.5]);
    let unit = |request_id| EquipmentCommand::SetUnitEnabled {
        request_id,
        id: 1,
        revision: 0,
        yaw,
        pitch,
        enabled: true,
    };
    change(&mut w, car, Change::Board(10));
    deny(&mut w, unit(1), HIDDEN);
    assert_eq!(
        w.players[&1].connection.unit_request,
        Some((unit(1), Some(HIDDEN.into())))
    );
    change(&mut w, car, Change::Leave(10));
    deny(&mut w, unit(1), HIDDEN);
    accept(&mut w, unit(2));
    assert!(w.terrain.equipment[&1].unit_enabled);
    assert_eq!(w.players[&1].connection.unit_request, Some((unit(2), None)));
    w.tick += 6;
    change(&mut w, car, Change::Board(10));
    deny(&mut w, unit(2), "");
    deny(&mut w, unit(1), "单元控制请求已过期。");
    let settings = ThermalSettings {
        duty_fraction: 0.25,
        ..Default::default()
    };
    let thermal = EquipmentCommand::ConfigureThermal {
        id: 1,
        revision: 1,
        yaw,
        pitch,
        settings: settings.clone(),
    };
    deny(&mut w, thermal.clone(), HIDDEN);
    change(&mut w, car, Change::Leave(10));
    accept(&mut w, thermal);
    let device = &w.terrain.equipment[&1];
    assert_eq!(device.revision, 2);
    assert!(device.unit_enabled);
    assert_eq!(device.thermal.as_ref(), Some(&settings));
}

#[test]
fn assembly_replays_rejection_and_visible_report_then_invalidates_on_structure() {
    let (mut w, mut rx) = world(GameMode::Sandbox);
    while rx.try_recv().is_ok() {}
    seed(&mut w, EquipmentKind::HeatExchanger, [-1, 15, -6]);
    let (yaw, pitch) = sight(&w, 1, [-0.5, 15.5, -3.5]);
    let check = |w: &mut VoxelWorld, request_id| {
        no_commit(w, |w| {
            w.equipment_command(
                1,
                EquipmentCommand::CheckAssembly {
                    request_id,
                    id: 1,
                    revision: 0,
                    yaw,
                    pitch,
                },
            )
        });
        let report = w.players[&1].connection.assembly_report.clone().unwrap();
        assert_eq!(report.request_id, request_id);
        assert!(report.valid());
        report
    };
    let mut receipt = || match rx.try_recv().unwrap() {
        ServerMessage::AssemblyReport(r) => r,
        m => panic!("unexpected message {m:?}"),
    };
    let frame = diagonal(&mut w);
    let rejected = check(&mut w, 1);
    assert_eq!(receipt(), rejected);
    assert_eq!(rejected.status, AssemblyStatus::Rejected);
    assert!(rejected.message == HIDDEN, "Wrong obstruction response");
    w.frontier.fleet.recover(frame, 1).unwrap();
    w.tick += 15;
    assert_eq!(check(&mut w, 1), rejected);
    assert_eq!(receipt(), rejected);
    assert_eq!(w.players[&1].connection.assembly_after, w.tick);
    let report = check(&mut w, 2);
    assert_eq!(receipt(), report);
    assert_eq!(report.status, AssemblyStatus::Incomplete);
    assert_eq!(report.lines.len(), 4);
    let frame = diagonal(&mut w);
    assert_eq!(check(&mut w, 2), report);
    assert_eq!(receipt(), report);
    w.frontier.fleet.recover(frame, 1).unwrap();
    let inventory_revision = w.players[&1].character.inventory.revision;
    accept(
        &mut w,
        EquipmentCommand::Remove {
            id: 1,
            revision: 0,
            yaw,
            pitch,
            inventory_revision,
        },
    );
    w.broadcast_assembly_reports();
    let stale = receipt();
    assert_eq!(stale.status, AssemblyStatus::Stale);
    assert!(stale.lines.is_empty());
    assert_eq!(check(&mut w, 2), stale);
    assert_eq!(receipt(), stale);
}

fn exchange(w: &mut VoxelWorld, text: &str, reason: &str) {
    let before = w.industry.revision();
    let frame = diagonal(w);
    no_commit(w, |w| w.player_command(1, text));
    assert_eq!(
        w.players[&1].actions.command_log.last().unwrap().text,
        reason
    );
    assert_eq!(w.players[&1].actions.command_after, w.tick + 15);
    w.frontier.fleet.recover(frame, 1).unwrap();
    no_commit(w, |w| w.player_command(1, text));
    assert!(
        w.players[&1].actions.command_log.last().unwrap().text == "指令操作过快，请稍后重试。",
        "Wrong command cooldown feedback"
    );
    w.tick += 15;
    w.player_command(1, text);
    assert_eq!(
        w.industry.revision(),
        before + 1,
        "{}",
        w.players[&1].actions.command_log.last().unwrap().text
    );
    assert_eq!(w.terrain.equipment[&1].revision, before + 1);
    assert_eq!(w.industry.next_equipment_id(), 2);
    w.tick += 15;
}

#[test]
fn sandbox_commands_use_confirmed_view_and_balance_only_successful_exchanges() {
    for kind in [EquipmentKind::Tank, EquipmentKind::Vessel] {
        let (mut w, _rx) = world(GameMode::Sandbox);
        seed(&mut w, kind, [-1, 15, -5]);
        let (yaw, pitch) = sight(&w, 1, [0., 15.6, -4.]);
        let p = w.players.get_mut(&1).unwrap();
        (p.character.yaw, p.character.pitch) = (yaw, pitch);
        let bag = p.character.inventory.clone();
        if kind == EquipmentKind::Tank {
            let hidden = "请在近处瞄准要注排的储罐。";
            exchange(&mut w, "/industry fill 1 10 300", hidden);
            assert!(w.industry.ledger().injected_moles > 0.);
            assert!(!w.terrain.equipment[&1].is_empty());
            exchange(&mut w, "/industry drain 1", hidden);
            let l = w.industry.ledger();
            assert_eq!(l.drained_moles, l.injected_moles);
            assert!((l.injected_energy_j - l.drained_energy_j).abs() < 1e-5);
        } else {
            let hidden = "请在近处瞄准密闭容器。";
            exchange(&mut w, "/industry charge 1 1000 1000 320", hidden);
            assert_eq!(w.industry.ledger().hydro_injected_moles, [1000., 1000.]);
            exchange(&mut w, "/industry heat 1 1000", hidden);
            exchange(&mut w, "/industry drain 1", hidden);
            let l = w.industry.ledger();
            assert_eq!(l.hydro_drained_moles, l.hydro_injected_moles);
            assert_eq!(l.heat_added_j, 1000.);
            assert!((l.hydro_injected_energy_j + 1000. - l.hydro_drained_energy_j).abs() < 1e-5);
        }
        assert!(w.terrain.equipment[&1].is_empty());
        assert_eq!(w.terrain.equipment[&1].internal_energy_j, 0.);
        assert_eq!(w.players[&1].character.inventory, bag);
    }
}
