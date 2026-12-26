use super::topology::links;
use super::*;
use exa_model::{ControlState, HeatControlMode, ReadingQuality, ThermalReading};

fn device(id: u64, kind: EquipmentKind, origin: [i32; 3]) -> Equipment {
    Equipment {
        id,
        revision: 0,
        kind,
        origin,
        axis: 0,
        contents: vec![],
        internal_energy_j: 0.0,
        enabled: true,
        unit_enabled: false,
        utility: kind.initial_utility(),
        opening: 1.0,
        pump_reversed: false,
        pipe_ends: None,
        tank_size: None,
        column_design: None,
        thermal: matches!(
            kind,
            EquipmentKind::HeatExchanger | EquipmentKind::Condenser | EquipmentKind::Reboiler
        )
        .then(exa_model::ThermalSettings::default),
        reading: None,
    }
}
fn water_exchanger() -> Vec<Equipment> {
    let mut ds = vec![
        device(1, EquipmentKind::Tank, [0, 10, 0]),
        device(2, EquipmentKind::Pump, [2, 10, 0]),
        device(3, EquipmentKind::Pipe, [3, 10, 0]),
        device(4, EquipmentKind::HeatExchanger, [4, 10, 0]),
        device(5, EquipmentKind::Pipe, [6, 10, 0]),
        device(6, EquipmentKind::Tank, [7, 10, 0]),
        device(7, EquipmentKind::Tank, [0, 10, 2]),
        device(8, EquipmentKind::Pump, [2, 10, 2]),
        device(9, EquipmentKind::Pipe, [3, 10, 2]),
        device(10, EquipmentKind::Pipe, [6, 10, 2]),
        device(11, EquipmentKind::Tank, [7, 10, 2]),
    ];
    for (i, t) in [(0, 350.0), (5, 350.0), (6, 295.0), (10, 295.0)] {
        fill_water(&mut ds[i], 4000.0, t).unwrap();
    }
    ds[3].thermal.as_mut().unwrap().mode = HeatControlMode::Manual;
    ds
}

fn exchanger(step: &FlowStep) -> &ThermalReading {
    step.devices[3]
        .reading
        .as_ref()
        .unwrap()
        .thermal
        .as_ref()
        .unwrap()
}

#[test]
fn opposing_pumps_stop_one_exchanger_channel_without_pausing_the_other() {
    let mut ds = water_exchanger();
    ds[2].kind = EquipmentKind::Pump;
    ds[2].enabled = true;
    ds[2].pump_reversed = true;
    let group = topology(&ds).unwrap().pop().unwrap();
    let stopped = group.solve(&ds, 0.2).unwrap();
    let heat = exchanger(&stopped);
    assert_eq!(heat.flow_m3_s[0], 0.0);
    assert_ne!(heat.flow_m3_s[1], 0.0);
    assert_eq!(heat.heat_w, 0.0);
    assert!(stopped.pump_work_j > 0.0);
    ds[2].pump_reversed = false;
    let running = group.solve(&ds, 0.2).unwrap();
    assert_ne!(exchanger(&running).heat_w, 0.0);
}

#[test]
fn stopped_channels_do_not_retain_flow_or_temperature_from_the_previous_step() {
    let mut ds = water_exchanger();
    ds[3].thermal.as_mut().unwrap().mode = HeatControlMode::OutletTemperature;
    let group = topology(&ds).unwrap().pop().unwrap();
    let running = group.solve(&ds, 0.2).unwrap();
    assert_ne!(exchanger(&running).heat_w, 0.0);
    for active in [[false, false], [true, false], [false, true]] {
        let mut ds = running.devices.clone();
        ds[1].enabled = active[0];
        ds[7].enabled = active[1];
        let step = group.solve(&ds, 0.2).unwrap();
        let r = exchanger(&step);
        assert_eq!(r.quality, ReadingQuality::NoFlow);
        assert_eq!(r.control_state, ControlState::Limited);
        assert_eq!(r.heat_w, 0.0);
        assert_eq!(r.inlet_temperature_k, r.outlet_temperature_k);
        for (side, flowing) in active.into_iter().enumerate() {
            assert_eq!(r.inlet_temperature_k[side].is_some(), flowing);
            assert_eq!(r.flow_m3_s[side] != 0.0, flowing);
        }
        audit(&ds, &step).unwrap();
    }
}

#[test]
fn counterflow_uses_signed_passages_and_the_equal_capacity_limit() {
    let mut ds = water_exchanger();
    let parallel = solve(&ds, 0.2).unwrap();
    ds[7].pump_reversed = true;
    let step = solve(&ds, 0.2).unwrap();
    let r = exchanger(&step);
    assert_eq!(r.quality, ReadingQuality::Available);
    assert!(r.flow_m3_s[0] > 0.0);
    assert_eq!(r.flow_m3_s[0], -r.flow_m3_s[1]);
    assert_eq!(step.devices[3].reading.as_ref().unwrap().flow_m3_s, 0.0);
    let capacity_w_k = r.flow_m3_s[0] * WATER_DENSITY_KG_M3 * WATER_HEAT_CAPACITY_J_KG_K;
    let expected_w = (295.0 - 350.0) / (1.0 / 1500.0 + 1.0 / capacity_w_k);
    assert!((r.heat_w - expected_w).abs() < 1e-8);
    assert!(r.heat_w < exchanger(&parallel).heat_w);
    audit(&ds, &step).unwrap();
}

#[test]
fn independent_exchangers_match_isolated_steps_even_with_reversed_packet_order() {
    let first = water_exchanger();
    let mut second = water_exchanger();
    for d in &mut second {
        d.id += 20;
        d.origin[2] += 10;
    }
    let settings = second[3].thermal.as_mut().unwrap();
    settings.mode = HeatControlMode::OutletTemperature;
    settings.target_temperature_k = 349.5;
    second[7].pump_reversed = true;
    let a = solve(&first, 0.2).unwrap();
    let b = solve(&second, 0.2).unwrap();
    assert_eq!(exchanger(&b).control_state, ControlState::Regulating);
    assert_ne!(exchanger(&a).heat_w, exchanger(&b).heat_w);

    // Exercise one channel index for both exchangers, bypassing group partitioning.
    let ds = [first, second].concat();
    let mut paths = routes(&ds, &links(&ds).unwrap()).unwrap();
    paths.reverse();
    let combined = solve_coupled(&ds, 0.2, &Ok(paths)).unwrap();
    assert_eq!(combined.pump_work_j, a.pump_work_j + b.pump_work_j);
    assert_eq!(combined.devices, [a.devices, b.devices].concat());
}

#[test]
fn duplicate_passage_is_reported_only_after_checking_heat_settings() {
    let mut ds = water_exchanger();
    let mut paths = routes(&ds, &links(&ds).unwrap()).unwrap();
    paths.push(paths[0].clone());
    let paths = Ok(paths);
    assert_eq!(
        solve_coupled(&ds, 0.2, &paths).err().unwrap(),
        "ambiguous heat passage"
    );
    ds[3].thermal = None;
    assert_eq!(
        solve_coupled(&ds, 0.2, &paths).err().unwrap(),
        "missing heat settings"
    );
}

fn near_boiling_exchanger(margin_k: f64) -> Vec<Equipment> {
    let mut ds = water_exchanger();
    // At full duration the pump adds 100 J and the exchanger removes less
    // than 1 J from side B. Its 4000 kg receiver warms by about 5.94e-6 K.
    ds[3].thermal.as_mut().unwrap().duty_fraction = 1e-4;
    for i in [6, 10] {
        drain_water(&mut ds[i]).unwrap();
        fill_water(&mut ds[i], 4000.0, 373.15 - margin_k).unwrap();
    }
    ds
}

#[test]
fn eighth_candidate_matches_fresh_short_step_with_rates_over_original_duration() {
    let ds = near_boiling_exchanger(6e-8);
    let paths = routes(&ds, &links(&ds).unwrap());
    let states = ds.iter().map(state).collect::<Result<Vec<_>, _>>().unwrap();
    let scale = 1.0 / 128.0;
    // The seventh attempt fails during receiver validation, after material and heat transfer.
    assert!(attempt(&ds, &states, paths.as_ref().unwrap(), 0.2, 2.0 * scale).is_err());
    let step = solve_coupled(&ds, 0.2, &paths).unwrap();
    let mut short = attempt(&ds, &states, paths.as_ref().unwrap(), 0.2 * scale, 1.0).unwrap();
    assert!(exchanger(&short).heat_w > 0.0);
    for d in &mut short.devices {
        let reading = d.reading.as_mut().unwrap();
        reading.flow_m3_s *= scale;
        if let Some(r) = &mut reading.thermal {
            r.flow_m3_s = r.flow_m3_s.map(|q| q * scale);
            r.heat_w *= scale;
        }
    }
    assert_eq!(step.devices, short.devices);
    assert_eq!(step.pump_work_j, short.pump_work_j);
    audit(&ds, &step).unwrap();
}

#[test]
fn failed_eighth_candidate_leaves_input_unchanged_even_if_a_ninth_would_pass() {
    let ds = near_boiling_exchanger(3e-8);
    let before = ds.clone();
    let paths = routes(&ds, &links(&ds).unwrap());
    let error = solve_coupled(&ds, 0.2, &paths).err().unwrap();
    assert!(error.contains("temperature outside single-liquid test range"));
    assert_eq!(ds, before);
    let states = ds.iter().map(state).collect::<Result<Vec<_>, _>>().unwrap();
    assert!(attempt(&ds, &states, paths.as_ref().unwrap(), 0.2, 1.0 / 256.0).is_ok());
}

#[test]
fn interleaved_ids_keep_exchanger_ports_local_and_results_ordered() {
    let mut heat = water_exchanger();
    for device in &mut heat {
        device.id *= 2;
    }
    let mut water = [
        device(1, EquipmentKind::Tank, [4, 10, -5]),
        device(7, EquipmentKind::Tank, [1, 10, -5]),
        device(19, EquipmentKind::Pump, [3, 10, -5]),
    ];
    fill_water(&mut water[1], 3000.0, 300.0).unwrap();
    let mut all = heat.clone();
    all.extend_from_slice(&water);
    all.sort_unstable_by_key(|d| d.id);
    let groups = topology(&all).unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].ids(), [1, 7, 19]);
    assert_eq!(
        groups[1].ids(),
        heat.iter().map(|d| d.id).collect::<Vec<_>>()
    );
    let a = groups[0].solve(&water, 0.2).unwrap();
    let b = groups[1].solve(&heat, 0.2).unwrap();
    assert!(water_moles(&a.devices[0]) > 0.0);
    assert_eq!(b.devices, solve(&heat, 0.2).unwrap().devices);
    let mut expected = a.devices;
    expected.extend(b.devices);
    expected.sort_unstable_by_key(|d| d.id);
    all.reverse();
    assert!(topology(&all).is_err());
    let combined = solve(&all, 0.2).unwrap();
    assert_eq!(combined.devices, expected);
    assert_eq!(combined.pump_work_j, a.pump_work_j + b.pump_work_j);

    // Route initialization and control changes leave topology equality intact.
    heat[3].thermal.as_mut().unwrap().mode = HeatControlMode::Off;
    heat[3].revision += 1;
    assert_eq!(groups[1], topology(&heat).unwrap()[0]);
    let off = groups[1].solve(&heat, 0.2).unwrap();
    assert_eq!(
        off.devices[3]
            .reading
            .as_ref()
            .unwrap()
            .thermal
            .as_ref()
            .unwrap()
            .heat_w,
        0.0
    );
    assert_ne!(off.devices[0].internal_energy_j, heat[0].internal_energy_j);
}

#[test]
fn column_connected_group_preserves_facts_while_other_group_runs() {
    let mut ds = water_exchanger();
    let mut column = device(100, EquipmentKind::Column, [20, 10, 0]);
    column.column_design = Some(exa_model::ColumnDesign::default());
    let mut vessel = device(101, EquipmentKind::Vessel, [18, 14, 0]);
    charge(&mut vessel, [1000.0, 1000.0], 320.0).unwrap();
    assert!(exa_model::geometry::connected(
        ports(&vessel)[1],
        ports(&column)[0]
    ));
    ds.extend([column.clone(), vessel.clone()]);
    let before = ds[0].contents.clone();
    let step = solve(&ds, 0.2).unwrap();
    assert_ne!(step.devices[0].contents, before);
    for original in [column, vessel] {
        let current = step.devices.iter().find(|d| d.id == original.id).unwrap();
        assert_eq!(current.contents, original.contents);
        assert_eq!(current.internal_energy_j, original.internal_energy_j);
        assert!(
            current
                .reading
                .as_ref()
                .unwrap()
                .status
                .contains("蒸馏塔尚未运行"),
            "Missing idle column status"
        );
    }
}
#[test]
fn every_new_planning_device_pauses_its_connected_group_without_touching_facts() {
    for kind in [
        EquipmentKind::RefluxColumn,
        EquipmentKind::Condenser,
        EquipmentKind::Reboiler,
        EquipmentKind::Tee,
    ] {
        let mut devices = water_exchanger();
        let mut planned = device(100, kind, [20, 10, 0]);
        if kind.is_column() {
            planned.column_design = Some(exa_model::ColumnDesign::default());
        }
        let connection = ports(&planned)[0];
        let mut source = device(
            101,
            EquipmentKind::Vessel,
            [18, connection.position[1] as i32, 0],
        );
        charge(&mut source, [1000.0, 1000.0], 320.0).unwrap();
        assert!(exa_model::geometry::connected(
            ports(&source)[1],
            connection
        ));
        devices.extend([planned.clone(), source.clone()]);
        let before = devices[0].contents.clone();
        let result = solve(&devices, 0.2).unwrap();
        assert_ne!(result.devices[0].contents, before);
        for old in [planned, source] {
            let new = result.devices.iter().find(|d| d.id == old.id).unwrap();
            assert_eq!(new.contents, old.contents);
            assert_eq!(new.internal_energy_j, old.internal_energy_j);
            assert!(
                new.reading.as_ref().unwrap().status.contains("尚未运行"),
                "New device did not report idle state"
            );
        }
    }
}
#[test]
fn sized_sealed_vessel_uses_its_volume_and_centroid() {
    let mut small = device(1, EquipmentKind::Vessel, [0, 10, 0]);
    let mut large = device(2, EquipmentKind::Vessel, [5, 10, 0]);
    large.tank_size = Some(exa_model::TankSize {
        diameter: 4,
        height: 8,
    });
    let ratio = tank_capacity_m3(&large) / tank_capacity_m3(&small);
    charge(&mut small, [1000.0, 1000.0], 320.0).unwrap();
    let external = charge(&mut large, [1000.0 * ratio; 2], 320.0).unwrap();
    let a = state(&small).unwrap().unwrap();
    let b = state(&large).unwrap().unwrap();
    assert!((a.temperature - b.temperature).abs() < 1e-5);
    assert!((a.pressure - b.pressure).abs() < 1.0);
    assert!((large.internal_energy_j / ratio - small.internal_energy_j).abs() < 1.0);
    let mass: f64 = [1000.0 * ratio; 2]
        .into_iter()
        .zip(thermo::MOLAR_MASS_KG)
        .map(|(n, m)| n * m)
        .sum();
    assert!((external - large.internal_energy_j - mass * G * (10.0 + 3.9)).abs() < 1e-6);
    heat(&mut large, 1000.0).unwrap();
    let result = solve(&[large.clone()], 0.2).unwrap();
    assert_eq!(result.devices[0].contents, large.contents);
    assert_eq!(result.devices[0].internal_energy_j, large.internal_energy_j);
    assert_eq!(
        result.devices[0].reading.as_ref().unwrap().capacity_m3,
        tank_capacity_m3(&large)
    );
}
#[test]
fn coupled_water_transport_respects_different_tank_areas() {
    let mut ds = vec![
        device(1, EquipmentKind::Tank, [0, 10, 0]),
        device(2, EquipmentKind::Pipe, [4, 10, 0]),
        device(3, EquipmentKind::Tank, [5, 10, 0]),
    ];
    ds[0].tank_size = Some(exa_model::TankSize {
        diameter: 4,
        height: 8,
    });
    // D4 nozzles use local z=1.5; align them with the narrow line at z=0.5.
    ds[0].origin[2] = -1;
    assert!(exa_model::geometry::connected(
        ports(&ds[0])[1],
        ports(&ds[1])[0]
    ));
    assert!(exa_model::geometry::connected(
        ports(&ds[1])[1],
        ports(&ds[2])[0]
    ));
    let a = tank_area_m2(&ds[0]);
    let b = tank_area_m2(&ds[2]);
    fill_water(&mut ds[0], a * 2000.0, 300.0).unwrap();
    fill_water(&mut ds[2], b * 1000.0, 300.0).unwrap();
    let before = ds.clone();
    let paths = routes(&ds, &links(&ds).unwrap());
    for _ in 0..20 {
        ds = solve_coupled(&ds, 0.2, &paths).unwrap().devices;
    }
    audit(
        &before,
        &FlowStep {
            devices: ds.clone(),
            pump_work_j: 0.0,
        },
    )
    .unwrap();
    assert!(water_moles(&ds[0]) < water_moles(&before[0]));
    assert!(volume(&ds[0]) / a > volume(&ds[2]) / b);
}
#[test]
fn bent_three_dimensional_heat_route_uses_world_elevation_and_conserves_energy() {
    let mut ds = water_exchanger();
    ds[0].origin[1] = 12;
    ds[1].kind = EquipmentKind::Pipe;
    ds[1].origin = [2, 12, 0];
    ds[1].pipe_ends = Some([0, 2]);
    let mut vertical = device(20, EquipmentKind::Pipe, [2, 11, 0]);
    vertical.axis = 1;
    vertical.pipe_ends = Some([2, 3]);
    let mut elbow = device(21, EquipmentKind::Pipe, [2, 10, 0]);
    elbow.pipe_ends = Some([1, 3]);
    ds.extend([vertical, elbow]);
    let forward = solve(&ds, 0.2).unwrap();
    let mut renumbered = ds.clone();
    for d in &mut renumbered {
        d.id = 100 - d.id;
    }
    let reverse = solve(&renumbered, 0.2).unwrap();
    for actual in &forward.devices {
        let other = reverse
            .devices
            .iter()
            .find(|d| d.origin == actual.origin && d.kind == actual.kind)
            .unwrap();
        assert!((water_moles(actual) - water_moles(other)).abs() < 1e-8);
        if actual.kind == EquipmentKind::HeatExchanger {
            let a = actual.reading.as_ref().unwrap().thermal.as_ref().unwrap();
            let b = other.reading.as_ref().unwrap().thermal.as_ref().unwrap();
            assert!((a.heat_w - b.heat_w).abs() < 1e-8);
            for (qa, qb) in a.flow_m3_s.into_iter().zip(b.flow_m3_s) {
                assert!((qa - qb).abs() < 1e-12);
            }
        }
    }
    let initial_n: f64 = ds.iter().map(water_moles).sum();
    let initial_e: f64 = ds.iter().map(stored_energy_j).sum();
    let donor = water_moles(&ds[0]);
    let mut work = 0.0;
    for _ in 0..20 {
        let step = solve(&ds, 0.2).unwrap();
        work += step.pump_work_j;
        ds = step.devices;
    }
    assert!(
        water_moles(ds.iter().find(|d| d.id == 1).unwrap()) < donor,
        "gravity must drive the elevated A loop without a pump"
    );
    assert!((ds.iter().map(water_moles).sum::<f64>() - initial_n).abs() < initial_n * 1e-12);
    assert!(
        (ds.iter().map(stored_energy_j).sum::<f64>() - initial_e - work).abs()
            < initial_e.abs() * 1e-10
    );
    assert!(
        ds.iter()
            .find(|d| d.id == 4)
            .unwrap()
            .reading
            .as_ref()
            .unwrap()
            .thermal
            .as_ref()
            .unwrap()
            .heat_w
            < 0.0
    );
    // A static A line with different bottom elevations has equal absolute
    // liquid surfaces. Local nozzle pressures alone would move it uphill.
    let mut equilibrium = water_exchanger();
    equilibrium[0].origin[1] = 11;
    equilibrium[1].enabled = true;
    equilibrium[1].kind = EquipmentKind::Pipe;
    equilibrium[1].origin = [2, 11, 0];
    equilibrium[1].pipe_ends = Some([0, 2]);
    let mut bottom = device(22, EquipmentKind::Pipe, [2, 10, 0]);
    bottom.pipe_ends = Some([1, 3]);
    equilibrium.push(bottom);
    for (index, liters) in [(0, 2000.0), (5, 2000.0 + TANK_AREA_M2 * 1000.0)] {
        equilibrium[index].contents.clear();
        equilibrium[index].internal_energy_j = 0.0;
        fill_water(&mut equilibrium[index], liters, 350.0).unwrap();
    }
    let before = water_moles(&equilibrium[0]);
    let result = solve(&equilibrium, 0.2).unwrap();
    assert!(
        (water_moles(result.devices.iter().find(|d| d.id == 1).unwrap()) - before).abs() < 1e-8
    );
}
#[test]
fn unequal_density_head_requires_one_consistent_donor_independent_of_identity() {
    for (base, a, b, height) in [
        (0.0, 800.0, 500.0, 2.0),
        (100000.0, 800.0, 500.0, -2.0),
        (-100000.0, 800.0, 500.0, 2.0),
    ] {
        let forward = hydrostatic_drive(base, a, b, height).unwrap();
        let reverse = hydrostatic_drive(-base, b, a, -height).unwrap();
        assert!((forward + reverse).abs() < 1e-8);
        let expected = base + if forward > 0.0 { a } else { b } * G * height;
        assert!((forward - expected).abs() < 1e-8);
    }
    for (base, a, b, height) in [
        (6000.0, 1000.0, 100.0, -1.0),
        (-6000.0, 100.0, 1000.0, 1.0),
        (6000.0, 100.0, 1000.0, -1.0),
    ] {
        assert!(hydrostatic_drive(base, a, b, height).is_err());
        assert!(hydrostatic_drive(-base, b, a, -height).is_err());
    }
}
#[test]
fn exchanger_conserves_two_circuits_and_total_energy_with_control_limits() {
    let initial = water_exchanger();
    let step = solve(&initial, 0.2).unwrap();
    let reading = step.devices[3]
        .reading
        .as_ref()
        .unwrap()
        .thermal
        .as_ref()
        .unwrap();
    assert!(reading.heat_w < 0.0);
    assert_eq!(reading.quality, ReadingQuality::Available);
    assert!(
        reading.outlet_temperature_k[0].unwrap() > reading.outlet_temperature_k[1].unwrap(),
        "finite co-current exchanger cannot cross its outlet temperatures"
    );
    for pair in [[0, 5], [6, 10]] {
        let before: f64 = pair.iter().map(|&i| water_moles(&initial[i])).sum();
        let after: f64 = pair.iter().map(|&i| water_moles(&step.devices[i])).sum();
        assert!((before - after).abs() < 1e-8);
    }
    audit(&initial, &step).unwrap();
    let mut target = initial.clone();
    let settings = target[3].thermal.as_mut().unwrap();
    settings.mode = HeatControlMode::OutletTemperature;
    settings.target_temperature_k = 250.0;
    let step = solve(&target, 0.2).unwrap();
    let r = step.devices[3]
        .reading
        .as_ref()
        .unwrap()
        .thermal
        .as_ref()
        .unwrap();
    assert_eq!(r.control_state, ControlState::Limited);
    assert!(r.outlet_temperature_k[0].unwrap() >= 295.0);
    target[1].enabled = false;
    let stopped = solve(&target, 0.2).unwrap();
    let r = stopped.devices[3]
        .reading
        .as_ref()
        .unwrap()
        .thermal
        .as_ref()
        .unwrap();
    assert_eq!(r.heat_w, 0.0);
    assert_eq!(r.quality, ReadingQuality::NoFlow);
}
#[test]
fn bad_island_preserves_inventory_without_stopping_healthy_heat_group() {
    let mut ds = water_exchanger();
    let mut bad = device(99, EquipmentKind::Tank, [20, 10, 0]);
    bad.contents = vec![MaterialAmount {
        material: "unknown:oil".into(),
        moles: 10.0,
    }];
    bad.internal_energy_j = 42.0;
    ds.push(bad.clone());
    let result = solve(&ds, 0.2).unwrap();
    assert!(
        result.devices[3]
            .reading
            .as_ref()
            .unwrap()
            .thermal
            .as_ref()
            .unwrap()
            .heat_w
            < 0.0
    );
    let paused = result.devices.last().unwrap();
    assert_eq!(paused.contents, bad.contents);
    assert_eq!(paused.internal_energy_j, 42.0);
    assert!(
        paused.reading.as_ref().unwrap().status.starts_with("暂停"),
        "Device did not report paused state"
    );
}

#[test]
fn exchanger_axis_readings_do_not_depend_on_tank_identity_order() {
    let ds = water_exchanger();
    let reference = solve(&ds, 0.2).unwrap();
    let expected = reference
        .devices
        .iter()
        .find(|d| d.id == 4)
        .unwrap()
        .reading
        .as_ref()
        .unwrap()
        .thermal
        .as_ref()
        .unwrap();
    let mut reversed_ids = ds;
    reversed_ids[0].id = 100;
    reversed_ids[6].id = 101;
    let actual = solve(&reversed_ids, 0.2).unwrap();
    let actual = actual
        .devices
        .iter()
        .find(|d| d.id == 4)
        .unwrap()
        .reading
        .as_ref()
        .unwrap()
        .thermal
        .as_ref()
        .unwrap();
    assert_eq!(actual.flow_m3_s, expected.flow_m3_s);
    assert!(actual.flow_m3_s.iter().all(|q| *q > 0.0));
    assert!((actual.heat_w - expected.heat_w).abs() < 1e-8);
}

#[test]
fn serial_exchangers_pause_without_identity_dependent_transport() {
    let mut ds = water_exchanger();
    ds[4].kind = EquipmentKind::HeatExchanger;
    ds[4].thermal = Some(exa_model::ThermalSettings {
        mode: HeatControlMode::Manual,
        ..Default::default()
    });
    ds[5].origin[0] = 8;
    ds[10].origin[0] = 8;
    ds.remove(9);
    for reorder in [false, true] {
        if reorder {
            ds[3].id = 90;
            ds[4].id = 89;
        }
        let step = solve(&ds, 0.2).unwrap();
        assert_eq!(step.pump_work_j, 0.0);
        for original in &ds {
            let actual = step.devices.iter().find(|d| d.id == original.id).unwrap();
            assert_eq!(actual.contents, original.contents);
            assert_eq!(actual.internal_energy_j, original.internal_energy_j);
            assert!(actual
                .reading
                .as_ref()
                .unwrap()
                .status
                .contains("multiple exchangers"));
        }
    }
}
#[test]
fn sealed_charge_heat_and_drain_facts_are_finite_and_failed_heat_is_atomic() {
    let mut vessel = device(1, EquipmentKind::Vessel, [0, 10, 0]);
    let supplied = charge(&mut vessel, [1000.0, 1000.0], 320.0).unwrap();
    assert_eq!(supplied, stored_energy_j(&vessel));
    let before = vessel.clone();
    assert!(charge(&mut vessel, [1.0, 1.0], 320.0).is_err());
    assert!(heat(&mut vessel, 1e15).is_err());
    assert_eq!(vessel, before);
    heat(&mut vessel, 1000.0).unwrap();
    assert!((stored_energy_j(&vessel) - supplied - 1000.0).abs() < 1e-7);
    let step = solve(&[vessel], 0.2).unwrap();
    let r = step.devices[0]
        .reading
        .as_ref()
        .unwrap()
        .thermal
        .as_ref()
        .unwrap();
    assert!(r.vapor_fraction.is_some());
    assert_eq!(r.quality, ReadingQuality::Available);
}
#[test]
fn hydrocarbon_water_exchanger_transports_phases_without_cross_contamination() {
    let mut ds = water_exchanger();
    for i in [0, 5] {
        ds[i].contents.clear();
        ds[i].internal_energy_j = 0.0;
        ds[i].kind = EquipmentKind::Vessel;
        charge(&mut ds[i], [1000.0, 1000.0], 320.0).unwrap();
    }
    let before = ds.clone();
    let result = solve(&ds, 0.2).unwrap();
    assert!(
        result
            .devices
            .iter()
            .all(|d| !d.reading.as_ref().unwrap().status.starts_with("暂停")),
        "At least one process device was unexpectedly paused"
    );
    let r = result.devices[3]
        .reading
        .as_ref()
        .unwrap()
        .thermal
        .as_ref()
        .unwrap();
    assert!(r.heat_w < 0.0, "{:?}", r);
    assert_eq!(r.quality, ReadingQuality::Available);
    assert!(thermo::amounts_from_materials(&result.devices[0].contents).unwrap()[0] < 1000.0);
    for component in 0..2 {
        let total: f64 = [0, 5]
            .iter()
            .map(|&i| {
                thermo::amounts_from_materials(&result.devices[i].contents).unwrap()[component]
            })
            .sum();
        assert!((total - 2000.0).abs() < 1e-8);
    }
    for i in [6, 10] {
        assert!(result.devices[i]
            .contents
            .iter()
            .all(|c| c.material == WATER_MATERIAL));
    }
    audit(&before, &result).unwrap();
    // A pump is not a compressor: no material crosses a pure-gas suction.
    for i in [0, 5] {
        ds[i].contents.clear();
        ds[i].internal_energy_j = 0.0;
        charge(&mut ds[i], [10.0, 10.0], 320.0).unwrap();
    }
    let gas = solve(&ds, 0.2).unwrap();
    assert_eq!(gas.devices[0].contents, ds[0].contents);
    assert_eq!(
        gas.devices[3]
            .reading
            .as_ref()
            .unwrap()
            .thermal
            .as_ref()
            .unwrap()
            .heat_w,
        0.0
    );
}
