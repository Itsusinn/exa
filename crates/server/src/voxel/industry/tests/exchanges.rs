use super::*;

#[test]
fn exchange_checks_player_then_aim_then_device_kind() {
    let (mut w, _rx) = world();
    place_tank(&mut w);
    let heat = Exchange::Heat(1000.0);
    let p = w.players.get_mut(&1).unwrap();
    p.character.yaw = std::f32::consts::PI;
    p.actions.open_container = Some([0, 80, 0]);
    assert_eq!(rejected_exchange(&mut w, 1, heat), "当前无法操作设备。");
    w.players.get_mut(&1).unwrap().actions.open_container = None;
    let water_hint = "请在近处瞄准要注排的储罐。";
    let sealed_hint = "请在近处瞄准密闭容器。";
    assert_eq!(rejected_exchange(&mut w, 1, heat), sealed_hint);
    assert_eq!(rejected_exchange(&mut w, 1, Exchange::Drain), water_hint);
    aim_at_tank(&mut w);
    assert_eq!(rejected_exchange(&mut w, 2, Exchange::Drain), water_hint);
    assert_eq!(rejected_exchange(&mut w, 2, heat), sealed_hint);
    assert_eq!(
        rejected_exchange(&mut w, 1, heat),
        "此指令需要密闭罐或再沸器。"
    );

    w.terrain.equipment.get_mut(&1).unwrap().kind = EquipmentKind::Vessel;
    w.players.get_mut(&1).unwrap().character.yaw = std::f32::consts::PI;
    assert_eq!(rejected_exchange(&mut w, 1, Exchange::Drain), sealed_hint);
    assert_eq!(rejected_exchange(&mut w, 1, FILL_WATER), water_hint);
}

#[test]
fn failed_exchange_preserves_reading_even_after_successful_trial() {
    let (mut w, _rx) = world();
    place_tank(&mut w);
    aim_at_tank(&mut w);
    w.player_command(1, "/industry fill 1 100");
    assert!(w.industry.ledger().injected_moles > 0.0);
    assert!(w.pause_group(&[1], "test observation"));
    assert!(w.terrain.equipment[&1].reading.is_some());

    // The counters are valid in isolation but disagree with the world at commit.
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj = 1;
    assert_eq!(
        rejected_exchange(&mut w, 1, Exchange::Drain),
        "industrial ledger does not match equipment"
    );
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj = 0;
    *w.industry.revision_for_test_mut() = i64::MAX as u64;
    assert_eq!(
        rejected_exchange(&mut w, 1, Exchange::Drain),
        "inventory revision exhausted"
    );

    // Trial validation takes precedence over revision exhaustion.
    w.industry.ledger_for_test_mut().injected_energy_j = 1e24;
    let fill = Exchange::FillWater {
        liters: 1000.0,
        temperature: 370.0,
    };
    assert_eq!(rejected_exchange(&mut w, 1, fill), "注排结果超出有效范围。");
}

#[test]
fn cooling_command_removes_heat_and_publishes_one_revision() {
    let (mut w, _rx) = world();
    place_tank(&mut w);
    w.terrain.equipment.get_mut(&1).unwrap().kind = EquipmentKind::Vessel;
    aim_at_tank(&mut w);
    w.player_command(1, "/industry charge 1 1000 1000 320");
    assert_eq!(w.industry.ledger().hydro_injected_moles, [1000.0; 2]);
    assert!(w.pause_group(&[1], "test observation"));
    let revision = w.industry.revision();
    let mut expected = w.terrain.equipment[&1].clone();
    assert!(expected.reading.take().is_some());
    expected.revision = revision + 1;
    expected.internal_energy_j -= 1000.0;
    let mut ledger = w.industry.ledger();
    ledger.heat_removed_j += 1000.0;

    w.tick += 15;
    w.player_command(1, "/industry heat 1 -1000");
    assert_eq!(w.terrain.equipment[&1], expected);
    assert_eq!(w.industry.ledger(), ledger);
    assert_eq!(w.industry.revision(), revision + 1);
}
