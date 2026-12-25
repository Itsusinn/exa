use super::*;
use crate::power::{PowerBudget, PowerError, PowerNode, PowerRole};
use crate::process::{fill_water, solve, topology, TANK_AREA_M2};
use exa_model::{Equipment, EquipmentKind::*};

const DT: f64 = 0.2;

fn device(id: u64, kind: EquipmentKind, x: i32, z: i32) -> Equipment {
    Equipment {
        id,
        revision: 0,
        kind,
        origin: [x, 10, z],
        axis: 0,
        tank_size: None,
        column_design: None,
        pipe_ends: None,
        contents: vec![],
        internal_energy_j: 0.0,
        enabled: true,
        unit_enabled: false,
        utility: None,
        opening: 1.0,
        pump_reversed: false,
        thermal: None,
        reading: None,
    }
}

fn circuit() -> Vec<Equipment> {
    let mut ds = vec![
        device(1, Tank, 0, 0),
        device(2, Pump, 2, 0),
        device(3, Valve, 3, 0),
        device(4, Tank, 4, 0),
    ];
    for i in [0, 3] {
        fill_water(&mut ds[i], 3000.0, 293.15).unwrap();
    }
    ds
}

fn node(id: u64, x: i32, z: i32, role: PowerRole) -> PowerNode {
    PowerNode {
        id,
        position: [x, 10, z],
        role,
    }
}

#[test]
fn both_pump_directions_charge_for_actual_flow_at_the_supplied_dt() {
    for reversed in [false, true] {
        let mut ds = circuit();
        ds[1].pump_reversed = reversed;
        let step = solve(&ds, 0.1).unwrap();
        let rate = step.devices[1].reading.as_ref().unwrap().flow_m3_s;
        assert_eq!(rate.is_sign_negative(), reversed);
        // Equal free surfaces, pump and open valve: 50 kPa / 3e6.
        assert!((rate.abs() - 1.0 / 60.0).abs() < 1e-15);
        assert_eq!(
            pump_demands(&step, 0.1).unwrap(),
            [Demand {
                load_id: 2,
                energy_mj: 83_334
            }]
        );
        assert!(pump_demands(&step, DT).is_err());
    }
}

#[test]
fn sub_millijoule_flow_still_requires_one_millijoule() {
    let mut ds = circuit();
    ds[2].opening = 0.001;
    let step = solve(&ds, DT).unwrap();
    assert!(step.pump_work_j > 0.0 && step.pump_work_j < 0.001);
    assert_eq!(
        pump_demands(&step, DT).unwrap(),
        [Demand {
            load_id: 2,
            energy_mj: 1
        }]
    );
}

#[test]
fn series_pumps_round_separately_and_reserve_both_grids_or_neither() {
    use PowerRole::*;
    let mut ds = circuit();
    ds[2].kind = Pump;
    // The donor can deliver only 2.000005 L above the nozzle, just over
    // 100,000 mJ per pump. Rounding their sum would undercharge by 1 mJ.
    ds[0] = device(1, Tank, 0, 0);
    fill_water(&mut ds[0], TANK_AREA_M2 * 500.0 + 2.000005, 293.15).unwrap();
    let mut step = solve(&ds, DT).unwrap();
    step.devices.reverse();
    let loads = pump_demands(&step, DT).unwrap();
    assert_eq!(
        loads,
        [2, 3].map(|load_id| Demand {
            load_id,
            energy_mj: 100_001
        })
    );
    let grids = |available_mj| {
        PowerBudget::new(&[
            node(2, 2, 0, Load),
            node(3, 3, 0, Load),
            node(5, 2, -1, Cable),
            node(6, 3, 1, Cable),
            node(
                7,
                2,
                -2,
                Generator {
                    available_mj: 100_001,
                },
            ),
            node(8, 3, 2, Generator { available_mj }),
        ])
        .unwrap()
    };
    let mut short = grids(100_000);
    assert_eq!(
        short.plan(&loads).unwrap_err(),
        PowerError::InsufficientPower {
            grid_id: 6,
            required_mj: 100_001,
            available_mj: 100_000
        }
    );
    short.plan(&loads[..1]).unwrap().commit();
    let mut full = grids(100_001);
    let plan = full.plan(&loads).unwrap();
    assert_eq!(
        plan.debits()
            .iter()
            .map(|d| (d.generator_id, d.energy_mj))
            .collect::<Vec<_>>(),
        [(7, 100_001), (8, 100_001)]
    );
    plan.commit();
}

#[test]
fn independent_groups_spend_one_shared_grid_budget() {
    use PowerRole::*;
    let mut ds = circuit();
    ds.extend(circuit().into_iter().map(|mut d| {
        d.id += 4;
        d.origin[2] += 2;
        d
    }));
    let groups = topology(&ds).unwrap();
    assert_eq!(groups.len(), 2);
    let mut budget = PowerBudget::new(&[
        node(2, 2, 0, Load),
        node(6, 2, 2, Load),
        node(9, 2, 1, Cable),
        node(
            10,
            3,
            1,
            Generator {
                available_mj: 333_333,
            },
        ),
    ])
    .unwrap();
    let first = groups[0].solve(&ds[..4], DT).unwrap();
    let second = groups[1].solve(&ds[4..], DT).unwrap();
    budget
        .plan(&pump_demands(&first, DT).unwrap())
        .unwrap()
        .commit();
    let loads = pump_demands(&second, DT).unwrap();
    assert_eq!(
        budget.plan(&loads).unwrap_err(),
        PowerError::InsufficientPower {
            grid_id: 9,
            required_mj: 166_667,
            available_mj: 166_666
        }
    );
}

#[test]
fn counterflow_exchanger_bills_each_pump_for_its_own_limited_transfer() {
    let mut ds = vec![
        device(1, Tank, 0, 0),
        device(2, Pump, 2, 0),
        device(3, HeatExchanger, 3, 0),
        device(4, Tank, 5, 0),
        device(5, Tank, 0, 2),
        device(6, Pump, 2, 2),
        device(7, Tank, 5, 2),
    ];
    ds[2].thermal = Some(exa_model::ThermalSettings {
        mode: exa_model::HeatControlMode::Manual,
        ..Default::default()
    });
    ds[5].pump_reversed = true;
    let heel_liters = TANK_AREA_M2 * 500.0;
    fill_water(&mut ds[0], heel_liters + 30.001, 350.0).unwrap();
    fill_water(&mut ds[6], heel_liters + 100.0105, 295.0).unwrap();
    let step = solve(&ds, DT).unwrap();
    let exchanger = step.devices[2]
        .reading
        .as_ref()
        .unwrap()
        .thermal
        .as_ref()
        .unwrap();
    assert!(exchanger.heat_w < 0.0);
    assert!(exchanger.flow_m3_s[0] > 0.0 && exchanger.flow_m3_s[1] < 0.0);
    // Both sides reach their own 1% donor limit.
    assert_eq!(
        pump_demands(&step, DT).unwrap(),
        [
            Demand {
                load_id: 2,
                energy_mj: 15_001
            },
            Demand {
                load_id: 6,
                energy_mj: 50_006
            },
        ]
    );
}

#[test]
fn splitter_bills_the_limited_inlet_and_each_active_branch_by_volume() {
    let mut ds = vec![
        device(1, Tank, 0, 0),
        device(2, Pump, 2, 0),
        device(3, Tee, 3, 0),
        device(4, Pump, 4, 0),
        device(5, Tank, 5, 0),
        device(6, Valve, 3, 1),
        device(7, Pipe, 3, 2),
        device(8, Pump, 4, 2),
        device(9, Tank, 5, 2),
    ];
    ds[2].axis = 3; // X trunk, +Z branch.
    ds[2].unit_enabled = true;
    ds[5].axis = 2;
    ds[6].pipe_ends = Some([1, 4]);
    fill_water(&mut ds[0], TANK_AREA_M2 * 500.0 + 100.0105, 293.15).unwrap();
    let step = solve(&ds, DT).unwrap();
    let loads = pump_demands(&step, DT).unwrap();
    // Splitter takes 1% above the nozzle (1.000105 L). The shorter
    // path has half the resistance of the branch with the elbow.
    assert_eq!(
        loads,
        [
            Demand {
                load_id: 2,
                energy_mj: 50_006
            },
            Demand {
                load_id: 4,
                energy_mj: 33_337
            },
            Demand {
                load_id: 8,
                energy_mj: 16_669
            },
        ]
    );
    ds[5].opening = 0.0;
    let closed = solve(&ds, DT).unwrap();
    let loads = pump_demands(&closed, DT).unwrap();
    assert_eq!(loads.iter().map(|d| d.load_id).collect::<Vec<_>>(), [2, 4]);
    ds[2].unit_enabled = false;
    let paused = solve(&ds, DT).unwrap();
    assert!(
        paused.devices[1]
            .reading
            .as_ref()
            .unwrap()
            .status
            .starts_with("暂停"),
        "Missing paused pump status"
    );
    assert!(pump_demands(&paused, DT).unwrap().is_empty());
}

#[test]
fn zero_work_skips_the_grid_but_even_tiny_unbacked_claims_fail() {
    let mut ds = circuit();
    ds[2].opening = 0.0;
    let closed = solve(&ds, DT).unwrap();
    let disconnected = solve(&ds[1..2], DT).unwrap();
    ds[1].kind = Pipe;
    ds[2].opening = 1.0;
    let balanced = solve(&ds, DT).unwrap();
    for mut step in [closed, disconnected, balanced] {
        assert_eq!(step.pump_work_j, 0.0);
        assert!(pump_demands(&step, DT).unwrap().is_empty());
        step.pump_work_j = f64::from_bits(1);
        assert!(pump_demands(&step, DT).is_err());
    }
}

#[test]
fn inconsistent_work_controls_and_readings_are_rejected() {
    let mut step = solve(&circuit(), DT).unwrap();
    let work = step.pump_work_j;
    for bad in [f64::NAN, f64::INFINITY, -1.0, 0.0, work + 1e-7, work - 1e-7] {
        step.pump_work_j = bad;
        assert!(pump_demands(&step, DT).is_err());
    }
    step.pump_work_j = work;
    for bad in [f64::NAN, f64::INFINITY, 0.0, -1.0, DT.next_up()] {
        assert!(pump_demands(&step, bad).is_err());
    }
    step.devices[1].enabled = false;
    assert!(pump_demands(&step, DT).is_err());
    step.devices[1].enabled = true;
    for bad in [f64::NAN, f64::INFINITY, 0.0, -1.0 / 60.0, 0.04] {
        step.devices[1].reading.as_mut().unwrap().flow_m3_s = bad;
        step.pump_work_j = if bad.is_finite() && bad != 0.0 {
            bad.abs() * PUMP_PRESSURE_PA * DT
        } else {
            work
        };
        assert!(pump_demands(&step, DT).is_err());
    }
    step.devices[1].reading = None;
    step.pump_work_j = 0.0;
    assert!(pump_demands(&step, DT).is_err());
}

#[test]
fn invalid_counts_and_ids_including_non_pump_duplicates_are_rejected() {
    let mut step = solve(&circuit(), DT).unwrap();
    for id in [0, i64::MAX as u64 + 1, 1, 2] {
        step.devices[3].id = id;
        assert!(pump_demands(&step, DT).is_err());
    }
    step.devices[3].id = 4;
    for id in 5..=MAX_EQUIPMENT as u64 + 1 {
        let mut extra = step.devices[0].clone();
        extra.id = id;
        step.devices.push(extra);
    }
    assert!(pump_demands(&step, DT).is_err());
    step.devices.clear();
    step.pump_work_j = 0.0;
    assert!(pump_demands(&step, DT).is_err());
}
