use super::*;
use exa_model::{
    utility::{GENERATOR_STEP_MILLIJOULES, PURIFIER_CAPACITY},
    EquipmentKind::*,
    UtilityInventory::{DrinkingWater, Fuel},
};

const SOURCE: [i32; 3] = [26, 6, 39];
const INTAKE: u64 = 6;
const PURIFIER: u64 = 7;
const GEN: u64 = 8;

fn login(w: &mut VoxelWorld) -> mpsc::Receiver<ServerMessage> {
    let (tx, rx) = mpsc::channel(64);
    w.register_profile(1, [1; 16], "Water".into(), tx).unwrap();
    rx
}

fn add(w: &mut VoxelWorld, id: u64, kind: EquipmentKind, x: i32, z: i32) {
    let mut d = device(id, kind, [x, 7, z]);
    d.utility = kind.initial_utility();
    d.enabled = matches!(kind, Pump | Generator | WaterIntake | WaterPurifier);
    assert!(d.valid() && !w.terrain.equipment.conflicts(&d));
    assert!(w.terrain.equipment.insert(id, d).is_none());
    *w.industry.next_equipment_id_for_test_mut() = w.industry.next_equipment_id().max(id + 1);
    *w.industry.revision_for_test_mut() += 1;
}

fn fuel(w: &mut VoxelWorld, mj: u64) {
    let generator = w.terrain.equipment.get_mut(&GEN).unwrap();
    let Some(Fuel(old)) = generator.utility else {
        panic!()
    };
    generator.utility = Some(Fuel(old + mj));
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj += mj;
    *w.industry.revision_for_test_mut() += 1;
}

// Both layouts share a real horizontal cable run. A bank at x=26 supplies
// the intake. The long layout places the purifier beyond pump, valve and pipe.
fn plant(remote: bool, mj: u64) -> (VoxelWorld, mpsc::Receiver<ServerMessage>, Runtime) {
    let mut w = VoxelWorld::fixture(17);
    w.mode = GameMode::Survival;
    let rx = login(&mut w);
    w.terrain.set(SOURCE, WATER);
    add(&mut w, 1, Tank, 27, 40);
    if remote {
        add(&mut w, 2, Pump, 29, 40);
        add(&mut w, 3, Valve, 30, 40);
        add(&mut w, 4, Pipe, 31, 40);
        add(&mut w, 5, Tank, 32, 40);
        add(&mut w, 10, Cable, 29, 39);
    }
    add(
        &mut w,
        PURIFIER,
        WaterPurifier,
        if remote { 32 } else { 28 },
        39,
    );
    add(&mut w, INTAKE, WaterIntake, 27, 39);
    add(&mut w, GEN, Generator, 30, 37);
    for x in 27..=32 {
        add(&mut w, x as u64, Cable, x, 38);
    }
    fuel(&mut w, mj);
    (w, rx, Runtime::default())
}

fn enable(w: &mut VoxelWorld, id: u64, on: bool) {
    *w.industry.revision_for_test_mut() += 1;
    let d = w.terrain.equipment.get_mut(&id).unwrap();
    d.enabled = on;
    d.reading = None;
    d.revision = w.industry.revision();
}

fn seed(w: &mut VoxelWorld, id: u64, liters: f64) {
    let tank = w.terrain.equipment.get_mut(&id).unwrap();
    let dose = process::fill_water_up_to(tank, liters, 293.15).unwrap();
    w.industry.ledger_for_test_mut().injected_moles += dose.moles;
    w.industry.ledger_for_test_mut().injected_energy_j += dose.energy_j;
}

fn liters(w: &VoxelWorld, id: u64) -> f64 {
    water_moles(&w.terrain.equipment[&id]) * WATER_MOLAR_MASS_KG
}

fn status(w: &VoxelWorld, id: u64) -> &str {
    let r = w.terrain.equipment[&id].reading.as_ref().unwrap();
    assert!(r.valid());
    &r.status
}

fn unchanged(w: &mut VoxelWorld, rt: &mut Runtime, id: u64, reason: &str) {
    let facts = w.terrain.equipment.clone();
    let ledger = w.industry.ledger();
    rt.advance_online(w, vec![]);
    assert!(status(w, id).contains(reason), "{}", status(w, id));
    assert_eq!(w.industry.ledger(), ledger);
    for (&id, d) in &w.terrain.equipment {
        let mut expected = facts[&id].clone();
        if d.kind.is_utility() && d.enabled {
            expected.reading.clone_from(&d.reading);
        }
        assert_eq!(*d, expected);
    }
}

fn audit(w: &VoxelWorld) -> (f64, f64) {
    let ledger = &w.industry.ledger();
    assert!(ledger.valid_for(w.terrain.equipment.values()));
    let mut n = 0.;
    let mut e = 0.;
    for d in w.terrain.equipment.values() {
        assert!(d.valid());
        if d.kind == Tank {
            let mass = water_moles(d) * WATER_MOLAR_MASS_KG;
            let level = mass / WATER_DENSITY_KG_M3 / process::TANK_AREA_M2;
            n += water_moles(d);
            e += d.internal_energy_j + mass * 9.80665 * (f64::from(d.origin[1]) + level / 2.);
        }
    }
    let dn = n + ledger.drained_moles - ledger.injected_moles;
    let de = e + ledger.drained_energy_j - ledger.injected_energy_j - ledger.pump_work_j;
    assert!(dn.abs() < 1e-8 && de.abs() < 1e-5, "{dn:e} mol, {de:e} J");
    (dn.abs(), de.abs())
}

#[test]
fn empty_tanks_to_full_stock_via_side_nozzle_pump_valve_and_pipe_then_reopen() {
    let (mut w, _rx, mut rt) = plant(true, 240_000_000);
    let mut pending = vec![];
    let (mut peak_n, mut peak_e) = (0_f64, 0_f64);
    let mut paid = 0;
    let mut steps = 0;
    let mut pumped = 0;
    while w.industry.ledger().utility.produced < u64::from(PURIFIER_CAPACITY) {
        steps += 1;
        assert!(steps <= 220);
        let before = [1, 5].map(|id| liters(&w, id));
        let old = w.industry.ledger().utility;
        let inputs = rt.advance_online(&mut w, pending);
        let ledger = &w.industry.ledger();
        let now = ledger.utility;
        let (dn, de) = audit(&w);
        peak_n = peak_n.max(dn);
        peak_e = peak_e.max(de);
        assert_eq!(w.terrain.get(SOURCE), WATER);
        assert_eq!(now.intake_mj, 200_000 * steps);
        assert_eq!(now.purifier_mj, 300_000 * now.produced);
        assert_eq!(now.pump_mj, paid);
        assert!(
            now.pump_mj - old.pump_mj + now.intake_mj - old.intake_mj + now.purifier_mj
                - old.purifier_mj
                <= GENERATOR_STEP_MILLIJOULES
        );
        assert_eq!(
            w.terrain.equipment[&PURIFIER].utility,
            Some(DrinkingWater(now.produced as u32))
        );
        assert!((ledger.injected_moles * WATER_MOLAR_MASS_KG - 10. * steps as f64).abs() < 1e-9);
        assert!(
            (ledger.drained_moles * WATER_MOLAR_MASS_KG - 0.5 * now.produced as f64).abs() < 1e-9
        );
        if before[0] <= process::TANK_AREA_M2 * 500. {
            assert_eq!((now.pump_mj, now.produced), (0, 0));
            assert_eq!(liters(&w, 5), 0.);
            assert!(
                status(&w, PURIFIER).contains("原水不足"),
                "Missing raw water shortage"
            );
        } else {
            pumped += 1;
            assert!(now.pump_mj > old.pump_mj);
            assert_eq!(now.produced, old.produced + 1);
            assert!(
                status(&w, PURIFIER) == "净水中",
                "Expected active purification"
            );
            for id in [1, 2, 3, 4, 5] {
                assert_eq!(status(&w, id), "flowing");
            }
        }
        for (id, old_liters) in [1, 5].into_iter().zip(before) {
            if id == 5 && steps == 1 {
                continue;
            }
            let r = w.terrain.equipment[&id].reading.as_ref().unwrap();
            assert_eq!(r.capacity_m3, process::TANK_CAPACITY_M3);
            assert!((r.volume_m3 * 1000. - liters(&w, id)).abs() < 1e-10);
            let dv = (liters(&w, id) - old_liters) / 1000.;
            assert!((r.flow_m3_s * STEP_SECONDS - dv).abs() < 1e-13);
        }
        let out = solve_loop(inputs);
        paid += (out.result.as_ref().unwrap().pump_work_j * 1000.).ceil() as u64;
        pending = vec![out];
    }
    assert_eq!((steps, pumped), (192, 64));
    assert!(w.terrain.equipment.values().all(|d| d.revision == 0));
    println!(
        "steps={steps} pumped={pumped} liters={:?} peak={peak_n:e} mol {peak_e:e} J ledger={:?}",
        [1, 5].map(|id| liters(&w, id)),
        w.industry.ledger()
    );
    let ledger = w.industry.ledger();
    w.unregister_player(1);
    assert!(rt.advance_online(&mut w, pending).is_empty());
    assert!(rt.advance_online(&mut w, vec![]).is_empty());
    assert_eq!(ledger, w.industry.ledger());
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r6-c2c-validation");
    std::fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = dir.path().join("world.bin");
    w.save(&path).unwrap();
    let mut loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(loaded.mode, GameMode::Survival);
    assert_eq!(ledger, loaded.industry.ledger());
    for (&id, d) in &w.terrain.equipment {
        let mut expected = d.clone();
        expected.reading = None;
        assert_eq!(loaded.terrain.equipment[&id], expected);
    }
    let _rx = login(&mut loaded);
    let mut rt = Runtime::default();
    let next = rt.advance_online(&mut loaded, vec![]);
    assert_eq!(
        loaded.industry.ledger().utility.intake_mj,
        ledger.utility.intake_mj + 200_000
    );
    assert_eq!(
        loaded.industry.ledger().utility.pump_mj,
        ledger.utility.pump_mj
    );
    assert!(
        status(&loaded, PURIFIER).contains("库存已满"),
        "Missing full stock status after reload"
    );
    rt.advance_online(&mut loaded, vec![solve_loop(next)]);
    assert!(loaded.industry.ledger().utility.pump_mj > ledger.utility.pump_mj);
    assert_eq!(loaded.industry.ledger().utility.produced, 64);
    assert_eq!(loaded.industry.ledger().drained_moles, ledger.drained_moles);
    assert_eq!(
        loaded.industry.ledger().drained_energy_j,
        ledger.drained_energy_j
    );
    audit(&loaded);
}

#[test]
fn pump_then_intake_then_purifiers_share_one_step_limit_and_retry() {
    let (mut w, _rx, mut rt) = plant(true, 3_000_000);
    seed(&mut w, 1, 2000.);
    add(&mut w, 9, WaterPurifier, 28, 39);
    for id in [INTAKE, PURIFIER, 9] {
        enable(&mut w, id, false);
    }
    let out = solve_loop(rt.advance_online(&mut w, vec![]));
    assert!(out.result.as_ref().unwrap().pump_work_j > 0.);
    for id in [INTAKE, PURIFIER, 9] {
        enable(&mut w, id, true);
    }
    let work = rt.advance_online(&mut w, vec![out]);
    let u = w.industry.ledger().utility;
    assert!((1..=200_000).contains(&u.pump_mj));
    assert_eq!(
        (u.intake_mj, u.purifier_mj, u.produced),
        (200_000, 300_000, 1)
    );
    assert_eq!(
        w.terrain.equipment[&PURIFIER].utility,
        Some(DrinkingWater(1))
    );
    assert_eq!(w.terrain.equipment[&9].utility, Some(DrinkingWater(0)));
    assert!(status(&w, 9).contains("供电不足"), "Missing power shortage");
    assert_eq!(
        w.terrain.equipment[&GEN].utility,
        Some(Fuel(2_500_000 - u.pump_mj))
    );
    audit(&w);
    enable(&mut w, INTAKE, false);
    rt.advance_online(&mut w, vec![solve_loop(work)]);
    let next = w.industry.ledger().utility;
    assert!(next.pump_mj > u.pump_mj);
    assert_eq!((next.intake_mj, next.produced), (200_000, 3));
    assert_eq!(w.terrain.equipment[&9].utility, Some(DrinkingWater(1)));
    audit(&w);
    println!("same grid, first {u:?}, retry {next:?}");
}

#[test]
fn exact_budget_and_one_mj_short_retry_on_an_idle_group_with_shared_tank() {
    let (mut w, _rx, mut rt) = plant(false, 199_999);
    let first = rt.advance_online(&mut w, vec![]);
    let next = rt.advance_online(&mut w, vec![first.into_iter().next().unwrap().solve()]);
    assert!(rt
        .advance_online(&mut w, next.into_iter().map(Input::solve).collect())
        .is_empty());
    let revision = w.industry.revision();
    unchanged(&mut w, &mut rt, INTAKE, "供电不足");
    assert_eq!(w.industry.revision(), revision);
    assert_eq!(liters(&w, 1), 0.);
    fuel(&mut w, 300_000);
    let work = rt.advance_online(&mut w, vec![]);
    assert_eq!(work.len(), 1);
    assert_eq!(w.terrain.equipment[&GEN].utility, Some(Fuel(299_999)));
    assert!(status(&w, INTAKE) == "取水中", "Expected active intake");
    assert!(
        status(&w, PURIFIER).contains("供电不足"),
        "Missing purifier power shortage"
    );
    assert_eq!(liters(&w, 1), 10.);
    enable(&mut w, INTAKE, false);
    unchanged(&mut w, &mut rt, PURIFIER, "供电不足");
    fuel(&mut w, 1);
    rt.advance_online(&mut w, vec![]);
    assert_eq!(w.terrain.equipment[&GEN].utility, Some(Fuel(0)));
    assert_eq!(
        w.terrain.equipment[&PURIFIER].utility,
        Some(DrinkingWater(1))
    );
    assert!((liters(&w, 1) - 9.5).abs() < 1e-12);
    let r = w.terrain.equipment[&1].reading.as_ref().unwrap();
    assert!((r.flow_m3_s + 0.0025).abs() < 1e-12);
    audit(&w);
}

#[test]
fn earlier_purifier_cannot_use_a_later_fill_or_block_a_cheaper_intake_on_failure() {
    let (mut w, _rx, mut rt) = plant(false, 400_000);
    // Keep the same physical layout but give the purifier a lower ID.
    w.terrain.equipment.remove(&PURIFIER);
    add(&mut w, 2, WaterPurifier, 28, 39);
    let work = rt.advance_online(&mut w, vec![]);
    assert!(
        status(&w, 2).contains("原水不足"),
        "Missing raw water shortage"
    );
    assert_eq!(liters(&w, 1), 10.);
    let work = rt.advance_online(&mut w, work.into_iter().map(Input::solve).collect());
    assert!(
        status(&w, 2).contains("供电不足"),
        "Missing purifier power shortage"
    );
    assert_eq!(liters(&w, 1), 20.);
    assert_eq!(w.terrain.equipment[&GEN].utility, Some(Fuel(0)));
    assert_eq!(w.industry.ledger().utility.produced, 0);
    fuel(&mut w, 300_000);
    rt.advance_online(&mut w, work.into_iter().map(Input::solve).collect());
    assert_eq!(w.terrain.equipment[&2].utility, Some(DrinkingWater(1)));
    assert!(
        status(&w, INTAKE).contains("供电不足"),
        "Missing intake power shortage"
    );
    assert!((liters(&w, 1) - 19.5).abs() < 1e-12);
    audit(&w);
}

#[test]
fn same_tank_live_stock_and_exact_step_cap_include_all_successful_loads() {
    let (mut w, _rx, mut rt) = plant(false, 1_600_000);
    add(&mut w, 9, WaterPurifier, 29, 41);
    for z in 39..=41 {
        add(&mut w, 100 + z as u64, Cable, 30, z);
    }
    rt.advance_online(&mut w, vec![]);
    assert_eq!(w.terrain.equipment[&GEN].utility, Some(Fuel(800_000)));
    assert_eq!(w.industry.ledger().utility.produced, 2);
    assert!((liters(&w, 1) - 9.).abs() < 1e-12);
    let r = w.terrain.equipment[&1].reading.as_ref().unwrap();
    assert!((r.flow_m3_s - 0.045).abs() < 1e-12);
    assert_eq!(r.temperature_k, Some(293.15));
    audit(&w);
}

#[test]
fn first_purifier_wins_last_full_dose_and_short_remainder_stays_in_tank() {
    for liters_in in [0.499, 0.5, 0.999] {
        let (mut w, _rx, mut rt) = plant(false, 800_000);
        w.terrain.equipment.remove(&INTAKE);
        add(&mut w, 9, WaterPurifier, 27, 39);
        seed(&mut w, 1, liters_in);
        rt.advance_online(&mut w, vec![]);
        let produced = u32::from(liters_in >= 0.5);
        assert_eq!(
            w.terrain.equipment[&PURIFIER].utility,
            Some(DrinkingWater(produced))
        );
        assert_eq!(w.terrain.equipment[&9].utility, Some(DrinkingWater(0)));
        assert_eq!(
            w.industry.ledger().utility.purifier_mj,
            300_000 * u64::from(produced)
        );
        assert!((liters(&w, 1) - (liters_in - 0.5 * f64::from(produced))).abs() < 1e-12);
        unchanged(&mut w, &mut rt, 9, "原水不足");
        audit(&w);
    }
}

#[test]
fn near_full_tank_bills_accepted_fraction_only_and_full_tank_costs_nothing() {
    let (mut w, _rx, mut rt) = plant(false, 200_000);
    enable(&mut w, PURIFIER, false);
    seed(&mut w, 1, process::TANK_CAPACITY_M3 * 1000. - 1.23456);
    rt.advance_online(&mut w, vec![]);
    assert_eq!(w.industry.ledger().utility.intake_mj, 24_692);
    assert_eq!(w.terrain.equipment[&GEN].utility, Some(Fuel(175_308)));
    let r = w.terrain.equipment[&1].reading.as_ref().unwrap();
    assert!((r.capacity_m3 - r.volume_m3).abs() < 1e-12);
    assert!((r.flow_m3_s - 0.00123456 / STEP_SECONDS).abs() < 1e-12);
    unchanged(&mut w, &mut rt, INTAKE, "已满");
    let revision = w.industry.revision();
    unchanged(&mut w, &mut rt, INTAKE, "已满");
    assert_eq!(revision, w.industry.revision());
    audit(&w);
}

#[test]
fn live_water_obstruction_unknown_missing_or_ambiguous_tank_and_cut_cable_stop_intake() {
    let (mut w, _rx, mut rt) = plant(false, 2_000_000);
    enable(&mut w, PURIFIER, false);
    rt.advance_online(&mut w, vec![]);
    assert_eq!(liters(&w, 1), 10.);
    w.terrain.set([26, 7, 39], STONE);
    unchanged(&mut w, &mut rt, INTAKE, "水源");
    w.terrain.set([26, 7, 39], AIR);
    w.terrain.set(SOURCE, STONE);
    unchanged(&mut w, &mut rt, INTAKE, "水源");
    w.terrain.set(SOURCE, WATER);
    let origin = Grid::origin(SOURCE);
    let section = w.terrain.blocks.remove(&origin).unwrap();
    unchanged(&mut w, &mut rt, INTAKE, "未知");
    w.terrain.blocks.insert(origin, section);
    let tank = w.terrain.equipment.remove(&1).unwrap();
    unchanged(&mut w, &mut rt, INTAKE, "底层");
    w.terrain.equipment.insert(1, tank);
    add(&mut w, 9, Tank, 25, 39);
    unchanged(&mut w, &mut rt, INTAKE, "不唯一");
    w.terrain.equipment.remove(&9);
    let cable = w.terrain.equipment.remove(&27).unwrap();
    unchanged(&mut w, &mut rt, INTAKE, "未连接电缆");
    w.terrain.equipment.insert(27, cable);
    enable(&mut w, GEN, false);
    unchanged(&mut w, &mut rt, INTAKE, "供电不足");
    enable(&mut w, GEN, true);
    rt.advance_online(&mut w, vec![]);
    assert_eq!(liters(&w, 1), 20.);
    assert_eq!(w.terrain.get(SOURCE), WATER);
    audit(&w);
}

#[test]
fn invalid_material_stock_or_ledger_and_failed_publication_preserve_facts() {
    let (mut w, _rx, mut rt) = plant(false, 2_000_000);
    seed(&mut w, 1, 2.);
    w.terrain.equipment.get_mut(&1).unwrap().contents[0].material = "unknown".into();
    unchanged(&mut w, &mut rt, INTAKE, "物料未知");
    unchanged(&mut w, &mut rt, PURIFIER, "物料未知");
    w.terrain.equipment.get_mut(&1).unwrap().contents[0].material = process::WATER_MATERIAL.into();
    let saved = w.industry.ledger();
    w.industry.ledger_for_test_mut().injected_moles = 1e24;
    w.industry.ledger_for_test_mut().drained_energy_j = 1e24;
    unchanged(&mut w, &mut rt, INTAKE, "账目超出");
    unchanged(&mut w, &mut rt, PURIFIER, "账目超出");
    *w.industry.ledger_for_test_mut() = saved.clone();
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj += 1;
    unchanged(&mut w, &mut rt, PURIFIER, "账目与库存不符");
    *w.industry.ledger_for_test_mut() = saved;
    enable(&mut w, INTAKE, false);
    w.terrain.equipment.get_mut(&PURIFIER).unwrap().utility = Some(DrinkingWater(65));
    unchanged(&mut w, &mut rt, PURIFIER, "无效");
    w.terrain.equipment.get_mut(&PURIFIER).unwrap().utility = Some(DrinkingWater(0));
    let ledger = w.industry.ledger();
    let facts = w.terrain.equipment.clone();
    *w.industry.revision_for_test_mut() = i64::MAX as u64;
    rt.advance_online(&mut w, vec![]);
    assert_eq!(w.terrain.equipment, facts);
    assert_eq!(w.industry.ledger(), ledger);
}

#[test]
fn invalid_grid_has_no_free_fallback_and_stopped_devices_preserve_diagnostics() {
    let (mut w, _rx, mut rt) = plant(false, 2_000_000);
    seed(&mut w, 1, 1.);
    w.terrain.equipment.get_mut(&27).unwrap().origin = [28, 7, 38];
    unchanged(&mut w, &mut rt, INTAKE, "供电网络无效");
    unchanged(&mut w, &mut rt, PURIFIER, "供电网络无效");
    w.terrain.equipment.get_mut(&27).unwrap().origin = [27, 7, 38];
    enable(&mut w, INTAKE, false);
    enable(&mut w, PURIFIER, false);
    assert!(
        w.pause_group(&[INTAKE, PURIFIER], "停机保留"),
        "Group did not enter the preserved pause state"
    );
    let facts = w.terrain.equipment.clone();
    let ledger = w.industry.ledger();
    rt.advance_online(&mut w, vec![]);
    assert_eq!(w.terrain.equipment, facts);
    assert_eq!(w.industry.ledger(), ledger);
}

#[test]
fn fast_relogin_drops_pending_pump_and_runs_one_water_step_without_catchup() {
    let (mut w, _rx, mut rt) = plant(true, 2_000_000);
    seed(&mut w, 1, 2000.);
    let pending = solve_loop(rt.advance_online(&mut w, vec![]));
    assert!(pending.result.as_ref().unwrap().pump_work_j > 0.);
    w.unregister_player(1);
    let _rx = login(&mut w);
    let work = rt.advance_online(&mut w, vec![pending]);
    assert_eq!(w.industry.ledger().utility.pump_mj, 0);
    assert_eq!(w.industry.ledger().utility.intake_mj, 400_000);
    assert_eq!(liters(&w, 5), 0.);
    rt.advance_online(&mut w, vec![solve_loop(work)]);
    assert!(w.industry.ledger().utility.pump_mj > 0);
    assert_eq!(w.industry.ledger().utility.produced, 1);
    audit(&w);
}

#[test]
fn sandbox_still_pumps_without_billing_and_ignores_enabled_water_machines() {
    let (mut w, _rx) = water_loop();
    add(&mut w, INTAKE, WaterIntake, 27, 39);
    add(&mut w, PURIFIER, WaterPurifier, 32, 39);
    w.terrain.set(SOURCE, WATER);
    let mut rt = Runtime::default();
    let out = powered_step(rt.advance_online(&mut w, vec![]));
    commit_pumped_step(&mut rt, &mut w, out);
    assert!(w.terrain.equipment[&INTAKE].reading.is_none());
    assert!(w.terrain.equipment[&PURIFIER].reading.is_none());
    assert_eq!(w.industry.ledger().utility, Default::default());
}
