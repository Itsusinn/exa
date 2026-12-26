use super::*;
use crate::process::topology::links;

fn prepared() -> Vec<Equipment> {
    let mut ds = exa_industry_fixtures::units([0, 20, 0]);
    for (id, n, t) in [
        (1, [1500.0; 2], 330.0),
        (3, [7000.0; 2], 330.0),
        (4, [200.0; 2], 320.0),
        (5, [200.0; 2], 310.0),
        (20, [7000.0; 2], 330.0),
        (22, [7000.0; 2], 330.0),
        (23, [7000.0; 2], 330.0),
    ] {
        charge(ds.get_mut(&id).unwrap(), n, t).unwrap();
    }
    fill_water(ds.get_mut(&6).unwrap(), 4000.0, 365.0).unwrap();
    fill_water(ds.get_mut(&8).unwrap(), 4000.0, 300.0).unwrap();
    for d in ds.values_mut() {
        d.unit_enabled = d.kind.is_process_unit();
    }
    ds.into_values().collect()
}
fn get(ds: &[Equipment], id: u64) -> &Equipment {
    ds.iter().find(|d| d.id == id).unwrap()
}
fn get_mut(ds: &mut [Equipment], id: u64) -> &mut Equipment {
    ds.iter_mut().find(|d| d.id == id).unwrap()
}
fn n(ds: &[Equipment], id: u64) -> [f64; 2] {
    thermo::amounts_from_materials(&get(ds, id).contents).unwrap()
}
fn changed(ds: &[Equipment], next: &[Equipment], id: u64) -> [f64; 2] {
    let a = n(ds, id);
    let b = n(next, id);
    [b[0] - a[0], b[1] - a[1]]
}
fn reading(ds: &[Equipment], id: u64) -> &ThermalReading {
    let d = get(ds, id);
    assert!(
        !d.reading.as_ref().unwrap().status.starts_with("暂停"),
        "Device {id} was unexpectedly paused"
    );
    d.reading.as_ref().unwrap().thermal.as_ref().unwrap()
}
fn group(ds: &[Equipment], id: u64) -> Vec<Equipment> {
    let groups = topology(ds).unwrap();
    let members = groups.iter().find(|g| g.ids().contains(&id)).unwrap();
    members
        .ids()
        .iter()
        .map(|&id| get(ds, id).clone())
        .collect()
}

#[test]
fn opposed_pumps_pause_a_unit_even_when_the_valve_between_them_is_closed() {
    let mut ds = prepared();
    get_mut(&mut ds, 13).opening = 0.0;
    let extra = ds.iter_mut().find(|d| d.origin == [-1, 20, 0]).unwrap();
    extra.kind = EquipmentKind::Pump;
    extra.axis = 0;
    extra.pipe_ends = None;
    extra.pump_reversed = true;
    extra.enabled = true;
    let mut batch = group(&ds, 1);
    let layout = topology(&batch).unwrap().pop().unwrap();
    let stopped = layout.solve(&batch, 0.2).unwrap();
    let reason = OperatingState::Paused("opposed pumps in unit line").status();
    assert_eq!(stopped.pump_work_j, 0.0);
    for (before, after) in batch.iter().zip(&stopped.devices) {
        assert_eq!(after.contents, before.contents);
        assert_eq!(after.internal_energy_j, before.internal_energy_j);
        assert_eq!(after.reading.as_ref().unwrap().status, reason);
    }
    get_mut(&mut batch, 10).pump_reversed = true;
    let resumed = layout.solve(&batch, 0.2).unwrap();
    assert!(resumed.pump_work_j > 0.0);
    assert_eq!(
        get(&resumed.devices, 10)
            .reading
            .as_ref()
            .unwrap()
            .flow_m3_s,
        0.0
    );
}

#[test]
fn duplicate_passages_are_checked_in_device_order_after_local_settings() {
    let mut ds = group(&prepared(), 1);
    let states = ds.iter().map(state).collect::<Result<Vec<_>, _>>().unwrap();
    let lines = lines(&ds, &links(&ds).unwrap()).unwrap();
    let utility = |id| {
        lines
            .iter()
            .find(|line| ds[line.a.device].id == id)
            .unwrap()
            .clone()
    };
    // The condenser's duplicate appears first, but the reboiler is checked first.
    let paths = [utility(8), utility(8), utility(6), utility(6)];
    let error = |ds: &[Equipment], count| {
        attempt(ds, &states, &paths[..count], 0.2, 0.2)
            .err()
            .unwrap()
    };
    get_mut(&mut ds, 2).thermal = None;
    assert_eq!(error(&ds, 4), "multiple streams in one unit passage");
    assert_eq!(error(&ds, 3), "missing unit heat control");
    get_mut(&mut ds, 1).thermal = None;
    assert_eq!(error(&ds, 4), "missing unit heat control");
}

#[test]
fn water_splitter_only_reports_pressure_after_balancing_a_flow() {
    let run = |liters, temperature, enabled| {
        let mut ds = group(&prepared(), 21);
        get_mut(&mut ds, 24).enabled = enabled;
        for id in [20, 22, 23] {
            let tank = get_mut(&mut ds, id);
            *tank = Equipment::empty(id, EquipmentKind::Tank, tank.origin);
            fill_water(tank, liters, temperature).unwrap();
        }
        let step = crate::process::solve(&ds, 0.2).unwrap();
        get(&step.devices, 21).reading.clone().unwrap()
    };
    let running = run(4000.0, 300.0, true);
    assert_eq!(running.pressure_pa, Some(137_698.823_695_612_37));
    assert_eq!(running.flow_m3_s, 0.008_045_977_011_494_246);
    // Pump heating permits only the last trial at this temperature.
    let limited = run(4000.0, 373.15 - 3.5e-8, true);
    assert_eq!(limited.flow_m3_s, running.flow_m3_s / 128.0);
    assert_eq!(limited.pressure_pa, running.pressure_pa);
    let below_nozzle = run(1000.0, 300.0, true);
    assert_eq!(below_nozzle.flow_m3_s, 0.0);
    assert!(below_nozzle.pressure_pa.unwrap() > ATM);
    let stopped = run(4000.0, 300.0, false);
    assert_eq!(stopped.pressure_pa, None);
    assert_eq!(stopped.status, OperatingState::from_flow(0.0).status());
}

#[test]
fn reboiler_and_condenser_transfer_the_actual_phases_and_conserve_finite_utilities() {
    let before = prepared();
    let state = state(get(&before, 1)).unwrap().unwrap().hydro.unwrap();
    let phase = state.vapor.as_ref().unwrap();
    let result = crate::process::solve(&before, 0.2).unwrap();
    let after = &result.devices;
    let condensate = changed(&before, after, 5);
    assert!(
        condensate.iter().sum::<f64>() > 0.0,
        "{:?}",
        get(after, 1).reading
    );
    assert!(
        (condensate[0] / condensate.iter().sum::<f64>() - phase.amounts[0] / phase.moles()).abs()
            < 1e-8
    );
    assert!(changed(&before, after, 4).iter().sum::<f64>() > 0.0);
    assert!(reading(after, 1).heat_w > 0.0);
    assert!(reading(after, 2).heat_w < 0.0);
    let outlet = reading(after, 2).vapor_fraction.unwrap();
    assert!(
        (0.0..1.0).contains(&outlet),
        "outlet vapor fraction {outlet}"
    );
    assert!(water_moles(get(after, 6)) < water_moles(get(&before, 6)));
    assert!(water_moles(get(after, 8)) < water_moles(get(&before, 8)));
    for id in [1, 3, 4, 5] {
        assert!(get(after, id)
            .contents
            .iter()
            .all(|c| c.material != WATER_MATERIAL));
    }
    for id in [6, 7, 8, 9] {
        assert!(get(after, id)
            .contents
            .iter()
            .all(|c| c.material == WATER_MATERIAL));
    }
    result.check_conservation(&before).unwrap();
}

#[test]
fn cached_splitter_checks_unit_enablement_on_every_step() {
    let mut batch = group(&prepared(), 21);
    let group = topology(&batch).unwrap().pop().unwrap();
    let running = group.solve(&batch, 0.2).unwrap();
    assert!(changed(&batch, &running.devices, 22).iter().sum::<f64>() > 0.0);
    get_mut(&mut batch, 21).unit_enabled = false;
    let stopped = group.solve(&batch, 0.2).unwrap();
    assert_eq!(stopped.pump_work_j, 0.0);
    for (before, after) in batch.iter().zip(&stopped.devices) {
        assert_eq!(after.contents, before.contents);
        assert_eq!(after.internal_energy_j, before.internal_energy_j);
        assert!(after
            .reading
            .as_ref()
            .unwrap()
            .status
            .contains("工艺单元尚未运行"));
    }
    get_mut(&mut batch, 21).unit_enabled = true;
    let restarted = group.solve(&batch, 0.2).unwrap();
    assert_eq!(restarted.devices, running.devices);
    assert_eq!(restarted.pump_work_j, running.pump_work_j);
}

#[test]
fn units_stop_without_mutation_and_independent_splitter_keeps_running() {
    let mut before = prepared();
    get_mut(&mut before, 2).unit_enabled = false;
    let result = crate::process::solve(&before, 0.2).unwrap();
    for id in [1, 3, 4, 5, 6, 7, 8, 9] {
        assert_eq!(get(&before, id).contents, get(&result.devices, id).contents);
        assert_eq!(
            get(&before, id).internal_energy_j,
            get(&result.devices, id).internal_energy_j
        );
    }
    assert!(
        changed(&before, &result.devices, 22).iter().sum::<f64>() > 0.0,
        "{:?}",
        get(&result.devices, 21).reading
    );
    result.check_conservation(&before).unwrap();
}

#[test]
fn stopped_utility_pumps_cannot_supply_heat_and_temperature_targets_are_limited() {
    let mut before = prepared();
    get_mut(&mut before, 11).enabled = false;
    get_mut(&mut before, 12).enabled = false;
    let result = crate::process::solve(&before, 0.2).unwrap();
    assert_eq!(reading(&result.devices, 1).heat_w, 0.0);
    assert_eq!(reading(&result.devices, 2).heat_w, 0.0);
    let mut targets = prepared();
    for (id, t) in [(1, 390.0), (2, 250.0)] {
        let control = get_mut(&mut targets, id).thermal.as_mut().unwrap();
        control.mode = HeatControlMode::OutletTemperature;
        control.target_temperature_k = t;
    }
    let result = crate::process::solve(&targets, 0.2).unwrap();
    assert_eq!(
        reading(&result.devices, 1).control_state,
        ControlState::Limited
    );
    assert_eq!(
        reading(&result.devices, 2).control_state,
        ControlState::Limited
    );
    result.check_conservation(&targets).unwrap();
}

#[test]
fn liquid_splitter_uses_branch_resistance_and_rejects_multiple_inlets() {
    let before = prepared();
    let base = crate::process::solve(&before, 0.2).unwrap();
    let a = changed(&before, &base.devices, 22).iter().sum::<f64>();
    let b = changed(&before, &base.devices, 23).iter().sum::<f64>();
    assert!(
        a > b && b > 0.0,
        "a={a} b={b} {:?}",
        get(&base.devices, 21).reading
    );
    let mut throttled = before.clone();
    get_mut(&mut throttled, 26).opening = 0.1;
    let next = crate::process::solve(&throttled, 0.2).unwrap();
    let ta = changed(&throttled, &next.devices, 22).iter().sum::<f64>();
    let tb = changed(&throttled, &next.devices, 23).iter().sum::<f64>();
    assert!(ta / tb < a / b);
    next.check_conservation(&throttled).unwrap();
    let mut wrong = before;
    for (id, count, t) in [(20, 200.0, 310.0), (22, 7000.0, 330.0), (23, 7000.0, 330.0)] {
        let d = get_mut(&mut wrong, id);
        d.contents.clear();
        d.internal_energy_j = 0.0;
        charge(d, [count; 2], t).unwrap();
    }
    let next = crate::process::solve(&wrong, 0.2).unwrap();
    for id in [20, 22, 23] {
        assert_eq!(get(&wrong, id).contents, get(&next.devices, id).contents);
        assert_eq!(
            get(&wrong, id).internal_energy_j,
            get(&next.devices, id).internal_energy_j
        );
    }
    assert!(
        get(&next.devices, 21)
            .reading
            .as_ref()
            .unwrap()
            .status
            .starts_with("暂停"),
        "Device 21 did not report paused state"
    );
}

#[test]
fn phase_ports_and_liquid_pumps_do_not_silently_transport_the_wrong_phase() {
    let before = prepared();
    let states: Vec<_> = before.iter().map(state).collect::<Result<_, _>>().unwrap();
    let reb = before.iter().position(|d| d.id == 1).unwrap();
    let receiver = before.iter().position(|d| d.id == 5).unwrap();
    assert!(transfer(
        &before,
        &states,
        End {
            device: reb,
            port: 2
        },
        End {
            device: receiver,
            port: 0
        },
        0.001,
        0.2,
        PUMP_PRESSURE_PA,
        vec![],
        false
    )
    .is_err());
    assert!(transfer(
        &before,
        &states,
        End {
            device: receiver,
            port: 0
        },
        End {
            device: reb,
            port: 2
        },
        0.001,
        0.2,
        0.0,
        vec![],
        false
    )
    .is_err());
    let mut dry = get(&before, 1).clone();
    dry.contents.clear();
    dry.internal_energy_j = 0.0;
    charge(&mut dry, [1.0; 2], 350.0).unwrap();
    let state = state(&dry).unwrap().unwrap().hydro.unwrap();
    assert!(state.liquid.is_none());
    let mut ds = group(&before, 1);
    *get_mut(&mut ds, 1) = dry;
    // Isolate the pool with the real finite utility route, closing both process valves.
    get_mut(&mut ds, 13).opening = 0.0;
    get_mut(&mut ds, 14).opening = 0.0;
    let states: Vec<_> = ds
        .iter()
        .map(super::state)
        .collect::<Result<_, _>>()
        .unwrap();
    let reb = ds.iter().position(|d| d.id == 1).unwrap();
    let lines = lines(&ds, &links(&ds).unwrap()).unwrap();
    let hot = lines
        .iter()
        .find(|line| line.passages.iter().any(|p| p.device == reb && p.side == 1))
        .unwrap();
    let mut transfers = vec![plan_line(&ds, &states, hot, 0.2).unwrap().unwrap()];
    let hot_before = transfers[0].packet.h;
    let (readings, _) = exchange(&ds, &states, &mut transfers, 0.2).unwrap();
    assert_eq!(readings[&reb].heat_w, 0.0);
    assert_eq!(transfers[0].packet.h, hot_before);
    // A pure-gas feed must not enter the separate liquid inlet either.
    let source = ds.iter().position(|d| d.id == 3).unwrap();
    let d = &mut ds[source];
    d.contents.clear();
    d.internal_energy_j = 0.0;
    charge(d, [1.0; 2], 350.0).unwrap();
    let states: Vec<_> = ds
        .iter()
        .map(super::state)
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(transfer(
        &ds,
        &states,
        End {
            device: source,
            port: 1
        },
        End {
            device: reb,
            port: 0
        },
        0.001,
        0.2,
        0.0,
        vec![],
        false
    )
    .err()
    .unwrap()
    .contains("requires liquid"));
}

#[test]
fn splitter_refuses_pressure_drop_flashing_and_retains_both_component_inventories() {
    let mut before = prepared();
    for id in [22, 23] {
        let d = get_mut(&mut before, id);
        d.contents.clear();
        d.internal_energy_j = 0.0;
        charge(d, [200.0; 2], 310.0).unwrap();
    }
    let after = crate::process::solve(&before, 0.2).unwrap();
    for id in [20, 22, 23] {
        assert_eq!(get(&before, id).contents, get(&after.devices, id).contents);
        assert_eq!(
            get(&before, id).internal_energy_j,
            get(&after.devices, id).internal_energy_j
        );
    }
    assert!(get(&after.devices, 21)
        .reading
        .as_ref()
        .unwrap()
        .status
        .contains("flashes"));
    after.check_conservation(&before).unwrap();
}

#[test]
fn backpressure_and_wrong_utility_material_reject_the_whole_process_proposal() {
    let mut before = prepared();
    let d = get_mut(&mut before, 5);
    let compressed = thermo::tp(330.0, 1_990_000.0, [1.0; 2]).unwrap();
    let n = process_capacity_m3(d) / compressed.volume_m3;
    d.contents.clear();
    d.internal_energy_j = 0.0;
    charge(d, [n; 2], 330.0).unwrap();
    let after = crate::process::solve(&before, 0.2).unwrap();
    for id in [1, 3, 4, 5, 6, 7, 8, 9] {
        assert_eq!(get(&before, id).contents, get(&after.devices, id).contents);
        assert_eq!(
            get(&before, id).internal_energy_j,
            get(&after.devices, id).internal_energy_j
        );
    }
    assert!(
        get(&after.devices, 1)
            .reading
            .as_ref()
            .unwrap()
            .status
            .starts_with("暂停"),
        "Device 1 did not report paused state"
    );
    let mut wrong = prepared();
    let d = get_mut(&mut wrong, 3);
    d.kind = EquipmentKind::Tank;
    d.contents.clear();
    d.internal_energy_j = 0.0;
    fill_water(d, 4000.0, 330.0).unwrap();
    let after = crate::process::solve(&wrong, 0.2).unwrap();
    for id in [1, 3, 4, 5, 6, 7, 8, 9] {
        assert_eq!(get(&wrong, id).contents, get(&after.devices, id).contents);
        assert_eq!(
            get(&wrong, id).internal_energy_j,
            get(&after.devices, id).internal_energy_j
        );
    }
    assert!(get(&after.devices, 1)
        .reading
        .as_ref()
        .unwrap()
        .status
        .contains("water"));
}

#[test]
fn process_solution_is_independent_of_equipment_identity_order() {
    let before = prepared();
    let baseline = crate::process::solve(&before, 0.2).unwrap();
    let mut reordered = before.clone();
    for d in &mut reordered {
        d.id = 10000 - d.id;
    }
    reordered.reverse();
    let after = crate::process::solve(&reordered, 0.2).unwrap();
    for d in &baseline.devices {
        let other = get(&after.devices, 10000 - d.id);
        assert_eq!(d.contents.len(), other.contents.len());
        for (a, b) in d.contents.iter().zip(&other.contents) {
            assert_eq!(a.material, b.material);
            assert!((a.moles - b.moles).abs() < 1e-8, "id {}", d.id);
        }
        assert!(
            (d.internal_energy_j - other.internal_energy_j).abs() < 1e-5,
            "id {}",
            d.id
        );
    }
    assert!((baseline.pump_work_j - after.pump_work_j).abs() < 1e-6);
}
