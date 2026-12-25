use super::*;
use crate::industry_data::UtilityLedger;
use exa_model::{EquipmentKind::*, UtilityInventory::Fuel};
use exa_process::power::Demand;

const FIRST_MJ: u64 = 115_366;

fn login(w: &mut VoxelWorld, id: u32) -> mpsc::Receiver<ServerMessage> {
    let (tx, rx) = mpsc::channel(64);
    w.register_profile(id, [id as u8; 16], format!("Worker{id}"), tx)
        .unwrap();
    rx
}

fn utility(w: &mut VoxelWorld, id: u64, kind: EquipmentKind, at: [i32; 3], mj: u64) {
    let mut d = device(id, kind, at);
    d.utility = kind.initial_utility();
    if kind == Generator {
        d.enabled = true;
        d.utility = Some(Fuel(mj));
        w.industry.ledger_for_test_mut().utility.fuel_loaded_mj += mj;
    }
    assert!(d.valid());
    assert!(w.terrain.equipment.insert(id, d).is_none());
    *w.industry.next_equipment_id_for_test_mut() = w.industry.next_equipment_id().max(id + 1);
    *w.industry.revision_for_test_mut() += 1;
}

fn wired(mj: u64) -> (VoxelWorld, mpsc::Receiver<ServerMessage>, Runtime) {
    let mut w = VoxelWorld::fixture(17);
    w.mode = GameMode::Survival;
    let rx = login(&mut w, 1);
    install_loop(&mut w, 0, 40);
    utility(&mut w, 6, Cable, [29, 8, 40], 0);
    utility(&mut w, 7, Generator, [29, 9, 40], mj);
    (w, rx, Runtime::default())
}

fn assert_stock(w: &VoxelWorld, id: u64, mj: u64) {
    assert_eq!(w.terrain.equipment[&id].utility, Some(Fuel(mj)));
    assert!(w.industry.ledger().valid_for(w.terrain.equipment.values()));
}

fn status(w: &VoxelWorld, id: u64) -> &str {
    &w.terrain.equipment[&id].reading.as_ref().unwrap().status
}

fn rejected(rt: &mut Runtime, w: &mut VoxelWorld, out: Output, reason: &str) -> Output {
    let before = w.terrain.equipment.clone();
    let ledger = w.industry.ledger();
    let next = rt.advance_online(w, vec![out]);
    assert_eq!(ledger, w.industry.ledger());
    for (&id, d) in &w.terrain.equipment {
        let mut expected = before[&id].clone();
        if !d.kind.is_utility() {
            let r = d.reading.as_ref().unwrap();
            assert!(
                r.status.contains(reason) && r.status.len() <= 96,
                "{}",
                r.status
            );
            assert_eq!(r.flow_m3_s, 0.);
            expected.reading.clone_from(&d.reading);
        }
        assert_eq!(d, &expected);
    }
    powered_step(next)
}

#[test]
fn first_step_books_rounded_fuel_and_exact_work_once_and_reopens() {
    let (mut w, _rx, mut rt) = wired(1_000_000);
    utility(&mut w, 8, Generator, [29, 8, 39], 1234);
    w.terrain.equipment.get_mut(&8).unwrap().enabled = false;
    utility(&mut w, 9, WaterIntake, [30, 8, 40], 0);
    utility(&mut w, 10, WaterPurifier, [31, 8, 40], 0);
    w.pause_group(&[9, 10], "保留单机诊断");
    let before = w.industry.revision();
    let out = powered_step(rt.advance_online(&mut w, vec![]));
    assert_eq!(rt.slots.len(), 1);
    let next = commit_pumped_step(&mut rt, &mut w, out);
    assert_eq!(next.len(), 1);
    assert_eq!(w.industry.revision(), before + 1);
    assert_eq!(w.industry.ledger().utility.pump_mj, FIRST_MJ);
    assert!((w.industry.ledger().pump_work_j - 115.36557516869).abs() < 1e-9);
    assert_stock(&w, 7, 1_000_000 - FIRST_MJ);
    assert_stock(&w, 8, 1234);
    for id in [9, 10] {
        assert!(
            status(&w, id).contains("保留单机诊断"),
            "Missing retained pump diagnostic"
        );
    }
    let total = |f: fn(&Equipment) -> f64| w.terrain.equipment.values().map(f).sum::<f64>();
    let ledger = &w.industry.ledger();
    let dm = total(water_moles) - ledger.injected_moles;
    let de = total(process::stored_energy_j) - ledger.injected_energy_j - ledger.pump_work_j;
    println!(
        "first {:.12} J, {} mJ, residuals {dm:e} mol {de:e} J",
        ledger.pump_work_j, ledger.utility.pump_mj
    );
    assert!(dm.abs() < 1e-9 && de.abs() < 1e-6);
    w.unregister_player(1);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r6-c2b-validation");
    std::fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = dir.path().join("world.bin");
    w.save(&path).unwrap();
    let mut loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(loaded.mode, GameMode::Survival);
    assert_eq!(loaded.industry.ledger(), w.industry.ledger());
    assert_stock(&loaded, 7, 1_000_000 - FIRST_MJ);
    for (&id, d) in &loaded.terrain.equipment {
        let mut expected = w.terrain.equipment[&id].clone();
        expected.reading = None;
        assert_eq!(d, &expected);
    }
    let _rx = login(&mut loaded, 1);
    let mut rt = Runtime::default();
    let out = powered_step(rt.advance_online(&mut loaded, vec![]));
    commit_pumped_step(&mut rt, &mut loaded, out);
    assert_stock(
        &loaded,
        7,
        1_000_000 - loaded.industry.ledger().utility.pump_mj,
    );
}

#[test]
fn live_disconnect_ambiguity_shutdown_and_one_mj_short_retry_without_edits() {
    let (mut w, _rx, mut rt) = wired(FIRST_MJ - 1);
    let out = powered_step(rt.advance_online(&mut w, vec![]));
    let cable = w.terrain.equipment.remove(&6).unwrap();
    *w.industry.revision_for_test_mut() += 1;
    let out = rejected(&mut rt, &mut w, out, "未连接");
    let revision = w.industry.revision();
    let out = rejected(&mut rt, &mut w, out, "未连接");
    assert_eq!(w.industry.revision(), revision);
    w.terrain.equipment.insert(6, cable);
    utility(&mut w, 8, Cable, [29, 7, 39], 0);
    let out = rejected(&mut rt, &mut w, out, "多个独立电网");
    w.terrain.equipment.remove(&8);
    *w.industry.revision_for_test_mut() += 1;
    let out = rejected(&mut rt, &mut w, out, "供电不足");
    let revision = w.industry.revision();
    let out = rejected(&mut rt, &mut w, out, "供电不足");
    assert_eq!(w.industry.revision(), revision);
    let generator = w.terrain.equipment.get_mut(&7).unwrap();
    generator.utility = Some(Fuel(FIRST_MJ));
    generator.enabled = false;
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj += 1;
    *w.industry.revision_for_test_mut() += 1;
    let out = rejected(&mut rt, &mut w, out, "供电不足");
    w.terrain.equipment.get_mut(&7).unwrap().enabled = true;
    *w.industry.revision_for_test_mut() += 1;
    commit_pumped_step(&mut rt, &mut w, out);
    assert_stock(&w, 7, 0);
    assert_eq!(w.terrain.equipment[&2].revision, 0);
}

fn series(w: &mut VoxelWorld, offset: u64) {
    let d = w.terrain.equipment.get_mut(&(offset + 4)).unwrap();
    d.kind = Pump;
    d.enabled = true;
}

#[test]
fn series_rounds_each_pump_up_before_summing() {
    let (mut w, _rx, mut rt) = wired(4);
    series(&mut w, 0);
    utility(&mut w, 8, Cable, [30, 8, 40], 0);
    utility(&mut w, 9, Cable, [31, 8, 40], 0);
    set_valve(&mut w, 0.0011);
    let out = powered_step(rt.advance_online(&mut w, vec![]));
    let work = out.result.as_ref().unwrap().pump_work_j;
    assert!((0.002..0.003).contains(&work));
    rt.advance_online(&mut w, vec![out]);
    assert_eq!(w.industry.ledger().pump_work_j, work);
    assert_eq!(w.industry.ledger().utility.pump_mj, 4);
    assert_stock(&w, 7, 0);
}

#[test]
fn series_pumps_require_both_grids_and_split_payment_across_generators() {
    let (mut w, _rx, mut rt) = wired(123_456);
    series(&mut w, 0);
    utility(&mut w, 8, Generator, [29, 8, 39], 76_544);
    utility(&mut w, 9, Cable, [31, 8, 40], 0);
    utility(&mut w, 10, Generator, [31, 9, 40], 200_000);
    w.terrain.equipment.get_mut(&10).unwrap().enabled = false;
    let out = powered_step(rt.advance_online(&mut w, vec![]));
    let out = rejected(&mut rt, &mut w, out, "供电不足");
    w.terrain.equipment.get_mut(&10).unwrap().enabled = true;
    let revision = w.industry.revision();
    rt.advance_online(&mut w, vec![out]);
    assert_eq!(w.industry.revision(), revision + 1);
    for id in [7, 8, 10] {
        assert_stock(&w, id, 0);
    }
    assert_eq!(w.industry.ledger().utility.pump_mj, 400_000);
    assert_eq!(w.industry.ledger().pump_work_j, 400.);
}

#[test]
fn same_grid_reversed_batch_uses_stable_priority_and_one_step_cap() {
    let (mut w, _rx, mut rt) = wired(2_000_000);
    install_loop(&mut w, 10, 43);
    install_loop(&mut w, 20, 46);
    series(&mut w, 0);
    series(&mut w, 10);
    for z in 41..=46 {
        utility(&mut w, z as u64, Cable, [29, 8, z], 0);
    }
    for z in [40, 43] {
        for x in [30, 31] {
            let id = w.industry.next_equipment_id();
            utility(&mut w, id, Cable, [x, 8, z], 0);
        }
    }
    let before = w.terrain.equipment[&21].clone();
    let batch = rt.advance_online(&mut w, vec![]);
    assert_eq!(batch.len(), 3);
    let out = batch.into_iter().rev().map(Input::solve).collect();
    let next = rt.advance_online(&mut w, out);
    assert_eq!(next.len(), 3);
    assert_eq!(w.industry.ledger().utility.pump_mj, 800_000);
    assert_eq!(w.industry.ledger().pump_work_j, 800.);
    assert_stock(&w, 7, 1_200_000);
    assert_eq!(status(&w, 2), "flowing");
    assert_eq!(status(&w, 12), "flowing");
    assert!(
        status(&w, 22).contains("供电不足"),
        "Missing grid power shortage"
    );
    assert_eq!(w.terrain.equipment[&21].contents, before.contents);
    println!("two groups spent 800000 mJ, third held, 1200000 mJ in stock");
    // A failed earlier group leaves allowance for later groups in this batch.
    let mut out: Vec<_> = next.into_iter().map(Input::solve).collect();
    out[0].result.as_mut().unwrap().devices[0].internal_energy_j += 1e5;
    rt.advance_online(&mut w, out);
    assert!(
        status(&w, 2).contains("守恒"),
        "Missing conservation message"
    );
    assert_eq!(status(&w, 22), "flowing");
    assert_stock(&w, 7, 1_200_000 - 400_000 - FIRST_MJ);
}

#[test]
fn last_disconnect_invalidates_even_a_fast_relogin_but_not_another_player_leaving() {
    let (mut w, _rx, mut rt) = wired(1_000_000);
    let before = w.terrain.equipment.clone();
    let ledger = w.industry.ledger();
    let pending = powered_step(rt.advance_online(&mut w, vec![]));
    w.unregister_player(1);
    let _rx = login(&mut w, 1);
    let fresh = powered_step(rt.advance_online(&mut w, vec![pending]));
    assert_eq!(w.terrain.equipment, before);
    assert_eq!(w.industry.ledger(), ledger);
    let _rx2 = login(&mut w, 2);
    w.unregister_player(2);
    let pending = powered_step(commit_pumped_step(&mut rt, &mut w, fresh));
    w.unregister_player(1);
    assert!(rt.advance_online(&mut w, vec![pending]).is_empty());
    assert!(rt.advance_online(&mut w, vec![]).is_empty());
    let _rx = login(&mut w, 1);
    let fresh = powered_step(rt.advance_online(&mut w, vec![]));
    assert_stock(&w, 7, 1_000_000 - FIRST_MJ);
    commit_pumped_step(&mut rt, &mut w, fresh);
    assert_stock(&w, 7, 1_000_000 - w.industry.ledger().utility.pump_mj);
}

#[test]
fn old_entry_points_bad_readings_and_worker_errors_cannot_grant_work_or_bill() {
    let (mut w, _rx, mut rt) = wired(1_000_000);
    let (revision, input) = w.industry_input().unwrap();
    let step = process::solve(&input, STEP_SECONDS).unwrap();
    assert!(step.pump_work_j > 0.);
    assert!(!w.apply_industry_result(revision, Ok(step)));
    let out = powered_step(rt.advance_online(&mut w, vec![]));
    assert!(!w.commit_group(out.input.group.ids(), out.result));
    assert_eq!(w.industry.revision(), revision);
    assert!(w.terrain.equipment.values().eq(&input));
    let mut out = powered_step(rt.advance_online(&mut w, vec![]));
    out.result.as_mut().unwrap().devices[1].reading = None;
    let mut out = rejected(&mut rt, &mut w, out, "reading");
    out.result.as_mut().unwrap().devices[1]
        .reading
        .as_mut()
        .unwrap()
        .flow_m3_s *= 0.5;
    let mut out = rejected(&mut rt, &mut w, out, "metered");
    out.result.as_mut().unwrap().devices[0] = w.terrain.equipment[&7].clone();
    let mut out = rejected(&mut rt, &mut w, out, "身份");
    out.result = Err("故障".repeat(100));
    let out = rejected(&mut rt, &mut w, out, "故障");
    assert_stock(&w, 7, 1_000_000);
    commit_pumped_step(&mut rt, &mut w, out);
}

#[test]
fn player_pump_switch_invalidates_pending_work_and_control_revision_survives_billing() {
    let (mut w, _rx, mut rt) = wired(500_000);
    let switch = |w: &mut VoxelWorld, enabled| {
        w.players.get_mut(&1).unwrap().character.body.position = [29.5, 7., 43.5];
        w.tick += 6;
        w.equipment_command(
            1,
            EquipmentCommand::Configure {
                id: 2,
                revision: w.terrain.equipment[&2].revision,
                yaw: 0.,
                pitch: (0.5 - exa_simulation::EYE_HEIGHT).atan2(3.),
                enabled,
                opening: 1.,
                pump_reversed: false,
            },
        );
        assert_eq!(w.terrain.equipment[&2].enabled, enabled);
    };
    let pending = powered_step(rt.advance_online(&mut w, vec![]));
    switch(&mut w, false);
    let stopped = solve_loop(rt.advance_online(&mut w, vec![pending]));
    assert_eq!(stopped.result.as_ref().unwrap().pump_work_j, 0.);
    let stale = solve_loop(rt.advance_online(&mut w, vec![stopped]));
    assert_stock(&w, 7, 500_000);
    switch(&mut w, true);
    let revision = w.terrain.equipment[&2].revision;
    let out = powered_step(rt.advance_online(&mut w, vec![stale]));
    commit_pumped_step(&mut rt, &mut w, out);
    assert_stock(&w, 7, 500_000 - FIRST_MJ);
    assert_eq!(w.terrain.equipment[&2].revision, revision);
    switch(&mut w, false);
}

#[test]
fn stale_controls_do_not_bill_and_closed_valves_sleep_without_power() {
    let (mut w, _rx, mut rt) = wired(1_000_000);
    let pending = powered_step(rt.advance_online(&mut w, vec![]));
    set_valve(&mut w, 0.);
    let before = w.terrain.equipment.clone();
    let work = rt.advance_online(&mut w, vec![pending]);
    assert_eq!(w.terrain.equipment, before);
    w.terrain.equipment.remove(&6);
    let closed = solve_loop(work);
    let again = solve_loop(rt.advance_online(&mut w, vec![closed]));
    assert!(rt.advance_online(&mut w, vec![again]).is_empty());
    assert_eq!(status(&w, 3), "closed");
    assert_stock(&w, 7, 1_000_000);
    assert_eq!(w.industry.ledger().utility.pump_mj, 0);
    set_valve(&mut w, 1.);
    let out = powered_step(rt.advance_online(&mut w, vec![]));
    utility(&mut w, 8, Cable, [29, 8, 40], 0);
    commit_pumped_step(&mut rt, &mut w, out);
    assert_stock(&w, 7, 1_000_000 - FIRST_MJ);
}

#[test]
fn candidate_rolls_back_on_bad_post_inventory_overflow_or_publication_failure() {
    let (mut w, _rx, mut rt) = wired(FIRST_MJ);
    let out = powered_step(rt.advance_online(&mut w, vec![]));
    let step = out.result.unwrap();
    let mut budget = industry::power::budget(&w).unwrap();
    let requests = [Demand {
        load_id: 2,
        energy_mj: FIRST_MJ,
    }];
    let delta = UtilityLedger {
        pump_mj: FIRST_MJ,
        ..Default::default()
    };
    let publish = |w: &mut VoxelWorld, budget: &mut _, delta| {
        let mut ledger = w.industry.ledger();
        ledger.pump_work_j += step.pump_work_j;
        industry::power::publish(
            &mut w.terrain.equipment,
            &mut w.industry,
            budget,
            &requests,
            step.devices.clone(),
            ledger,
            delta,
        )
    };
    let facts = w.terrain.equipment.clone();
    let ledger = w.industry.ledger();
    let revision = w.industry.revision();
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj += 1;
    assert!(publish(&mut w, &mut budget, delta).is_err());
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj = u64::MAX;
    w.industry.ledger_for_test_mut().utility.pump_mj = u64::MAX - 1;
    assert!(publish(&mut w, &mut budget, delta).is_err());
    *w.industry.ledger_for_test_mut() = ledger.clone();
    assert_eq!(w.industry.revision(), revision);
    *w.industry.revision_for_test_mut() = i64::MAX as u64;
    assert!(!publish(&mut w, &mut budget, delta).unwrap());
    assert_eq!(w.terrain.equipment, facts);
    assert_eq!(w.industry.ledger(), ledger);
    *w.industry.revision_for_test_mut() = revision;
    assert!(publish(&mut w, &mut budget, delta).unwrap());
    assert_stock(&w, 7, 0);
    assert!(budget.plan(&requests).is_err());
}
