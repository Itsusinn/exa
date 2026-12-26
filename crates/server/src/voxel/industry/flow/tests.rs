use super::*;
use crate::assembly::tests::device;
use crate::process::FlowStep;
use exa_model::{ThermalReading, UtilityInventory};

fn proposal(devices: impl Into<Vec<Equipment>>) -> FlowStep {
    FlowStep {
        devices: devices.into(),
        pump_work_j: 0.0,
    }
}

fn reading(flow_m3_s: f64) -> EquipmentReading {
    EquipmentReading {
        temperature_k: None,
        pressure_pa: None,
        volume_m3: 0.0,
        capacity_m3: 0.0,
        flow_m3_s,
        status: OperatingState::from_flow(flow_m3_s).status(),
        thermal: None,
    }
}

fn reject(world: &mut VoxelWorld, ids: &[u64], step: FlowStep, error: &str) {
    let before = world.terrain.equipment.clone();
    let ledger = world.industry.ledger();
    let revision = world.industry.revision();
    assert_eq!(world.commit_flow(ids, step, None), Err(error.into()));
    assert_eq!(world.terrain.equipment, before);
    assert_eq!(world.industry.ledger(), ledger);
    assert_eq!(world.industry.revision(), revision);
}

#[test]
fn incomplete_duplicate_and_foreign_results_keep_diagnostic_priority() {
    let mut world = VoxelWorld::fixture(17);
    let tank = |id| device(id, EquipmentKind::Tank, [id as i32 * 4, 7, 0]);
    for id in 1..=3 {
        world.terrain.equipment.insert(id, tank(id));
    }
    let ids = [1, 3];
    let invalid = "无效求解结果，物料已保留。";
    let changed = "求解结果改变设备身份或设置。";
    reject(&mut world, &ids, proposal([tank(4)]), invalid);
    reject(
        &mut world,
        &ids,
        proposal([tank(1), tank(4)]),
        "求解设备身份已变化。",
    );
    reject(&mut world, &ids, proposal([tank(1), tank(2)]), changed);
    reject(&mut world, &ids, proposal([tank(1), tank(1)]), changed);

    for _ in 0..2 {
        assert!(world.commit_group(&ids, Ok(proposal([tank(1), tank(1)]))));
        assert_eq!(world.industry.revision(), 1);
        assert_eq!(world.terrain.equipment[&2], tank(2));
        for id in ids {
            let mut actual = world.terrain.equipment[&id].clone();
            assert_eq!(
                actual.reading.take().unwrap().status,
                OperatingState::Paused(changed).status()
            );
            assert_eq!(actual, tank(id));
        }
    }
}

#[test]
fn authority_record_id_must_match_its_slot_before_accepting_a_proposal() {
    let old = device(8, EquipmentKind::Tank, [0, 7, 0]);
    let mut incoming = old.clone();
    incoming.id = 7;
    let records = BTreeMap::from([(7, old)]);
    assert_eq!(
        audit::validate_members(&records, &[7], &proposal([incoming])),
        Err("求解结果改变设备身份或设置。")
    );
}

#[test]
fn valid_geometry_cannot_authorize_new_specs_controls_or_fuel() {
    let mut world = VoxelWorld::fixture(17);
    let mut tank = device(1, EquipmentKind::Tank, [0, 7, 0]);
    let mut column = device(2, EquipmentKind::Column, [4, 7, 0]);
    column.column_design = Some(Default::default());
    let mut generator = device(3, EquipmentKind::Generator, [8, 7, 0]);
    generator.utility = Some(UtilityInventory::Fuel(0));
    let mut condenser = device(4, EquipmentKind::Condenser, [12, 7, 0]);
    for old in [&tank, &column, &generator, &condenser] {
        assert!(old.valid());
        world.terrain.equipment.insert(old.id, old.clone());
    }
    tank.tank_size = Some(Default::default());
    column.column_design.as_mut().unwrap().spec.feed_mol_s *= 2.0;
    generator.utility = Some(UtilityInventory::Fuel(1));
    condenser.unit_enabled = true;
    let mut thermal = world.terrain.equipment[&4].clone();
    thermal.thermal.as_mut().unwrap().target_temperature_k += 1.0;
    for forged in [tank, column, generator, condenser, thermal] {
        assert!(forged.valid());
        assert_eq!(
            forged.geometry(),
            world.terrain.equipment[&forged.id].geometry()
        );
        reject(
            &mut world,
            &[forged.id],
            proposal([forged]),
            "求解结果改变设备身份或设置。",
        );
    }
}

#[test]
fn energy_uses_process_order_before_publication_aligns_ids() {
    let mut world = VoxelWorld::fixture(17);
    let ids = [1, 2, 3];
    let mut tanks = ids.map(|id| device(id, EquipmentKind::Tank, [id as i32 * 4, 7, 0]));
    for (tank, energy) in tanks.iter_mut().zip([1e18, -1e18, 1.0]) {
        tank.internal_energy_j = energy;
        world.terrain.equipment.insert(tank.id, tank.clone());
    }
    // In process order the small term is lost, whereas in ID order it survives.
    tanks.swap(1, 2);
    reject(
        &mut world,
        &ids,
        proposal(tanks.clone()),
        "求解守恒校验失败，物料已保留。",
    );
    tanks[1].internal_energy_j = -1e18;
    tanks[2].internal_energy_j = 1.0;
    assert_eq!(
        world.commit_flow(&ids, proposal(tanks.clone()), None),
        Ok(true)
    );
    assert_eq!(world.industry.revision(), 1);
    for tank in tanks {
        assert_eq!(world.terrain.equipment[&tank.id], tank);
    }
}

#[test]
fn material_tolerance_applies_to_both_new_and_disappearing_components() {
    let mut world = VoxelWorld::fixture(17);
    let empty = device(1, EquipmentKind::Tank, [0, 7, 0]);
    let mut charged = empty.clone();
    charged.contents.push(MaterialAmount {
        material: "test:trace".into(),
        moles: 1e-8_f64.next_up(),
    });
    let error = "求解守恒校验失败，物料已保留。";
    world.terrain.equipment.insert(1, empty.clone());
    reject(&mut world, &[1], proposal([charged.clone()]), error);
    world.terrain.equipment.insert(1, charged.clone());
    reject(&mut world, &[1], proposal([empty.clone()]), error);
    charged.contents[0].material = "test:other".into();
    reject(&mut world, &[1], proposal([charged]), error);
    world.terrain.equipment.get_mut(&1).unwrap().contents[0].moles = 1e-8;
    assert_eq!(world.commit_flow(&[1], proposal([empty]), None), Ok(true));
    assert!(world.terrain.equipment[&1].contents.is_empty());
}

#[test]
fn exhausted_revision_precedes_validation_and_overflow_precedes_metering() {
    let mut world = VoxelWorld::fixture(17);
    world.mode = GameMode::Survival;
    let mut tank = device(1, EquipmentKind::Tank, [0, 7, 0]);
    world.terrain.equipment.insert(1, tank.clone());
    world.industry.ledger_for_test_mut().pump_work_j = 1e24;
    tank.internal_energy_j = 1e12;
    let mut step = proposal([tank]);
    step.pump_work_j = 1e12;
    reject(&mut world, &[1], step, "工业账目超出范围。");
    *world.industry.revision_for_test_mut() = i64::MAX as u64;
    assert_eq!(world.commit_flow(&[1], proposal([]), None), Ok(false));
    assert_eq!(world.industry.revision(), i64::MAX as u64);
    assert_eq!(world.industry.ledger().pump_work_j, 1e24);
    assert_eq!(world.terrain.equipment[&1].internal_energy_j, 0.0);
}

#[test]
fn thermal_timestamps_follow_changes_and_ignore_worker_time() {
    let mut world = VoxelWorld::fixture(17);
    world.mode = GameMode::Survival;
    let exchanger = device(1, EquipmentKind::HeatExchanger, [0, 7, 0]);
    world.terrain.equipment.insert(1, exchanger.clone());
    reject(
        &mut world,
        &[1],
        proposal([exchanger.clone()]),
        "missing or invalid solved equipment reading",
    );
    for (tick, heat_w, expected_tick, revision) in
        [(4, 0.0, 4, 1), (8, 0.0, 4, 1), (12, 1.0, 12, 2)]
    {
        world.tick = tick;
        let mut next = exchanger.clone();
        next.reading = Some(EquipmentReading {
            thermal: Some(ThermalReading {
                heat_w,
                sampled_at_tick: 99,
                ..Default::default()
            }),
            ..reading(0.0)
        });
        assert_eq!(world.commit_flow(&[1], proposal([next]), None), Ok(true));
        let reading = world.terrain.equipment[&1].reading.as_ref().unwrap();
        assert_eq!(
            reading.thermal.as_ref().unwrap().sampled_at_tick,
            expected_tick
        );
        assert_eq!(world.industry.revision(), revision);
    }
}

#[test]
fn metered_work_requires_a_budget_only_in_survival() {
    let mut world = VoxelWorld::fixture(17);
    let mut tank = device(1, EquipmentKind::Tank, [0, 7, 0]);
    let mut pump = device(2, EquipmentKind::Pump, [2, 7, 0]);
    pump.enabled = true;
    world.terrain.equipment.insert(1, tank.clone());
    world.terrain.equipment.insert(2, pump.clone());
    let rate = 0.01;
    let work = rate * crate::process::PUMP_PRESSURE_PA * industrial_runtime::STEP_SECONDS;
    tank.internal_energy_j += work;
    tank.reading = Some(reading(rate));
    pump.reading = Some(reading(rate));
    let step = || FlowStep {
        devices: vec![pump.clone(), tank.clone()],
        pump_work_j: work,
    };
    world.mode = GameMode::Survival;
    reject(&mut world, &[1, 2], step(), "供电网络无效。");
    world.mode = GameMode::Sandbox;
    assert_eq!(world.commit_flow(&[1, 2], step(), None), Ok(true));
    assert_eq!(world.industry.ledger().pump_work_j, work);
    assert_eq!(world.industry.ledger().utility.pump_mj, 0);
    assert_eq!(world.terrain.equipment[&1], tank);
    assert_eq!(world.terrain.equipment[&2], pump);
}

#[test]
fn pump_charge_accepts_exact_limit_and_rejects_overflow() {
    let mut demands = [
        Demand {
            load_id: 1,
            energy_mj: u64::MAX - 1,
        },
        Demand {
            load_id: 2,
            energy_mj: 1,
        },
    ];
    assert_eq!(pump_charge(&demands).unwrap().pump_mj, u64::MAX);
    demands[1].energy_mj += 1;
    assert_eq!(pump_charge(&demands), Err("泵耗电量超出范围。"));
}
