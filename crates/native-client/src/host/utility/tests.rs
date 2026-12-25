use super::*;
use exa_protocol::{
    EquipmentReading, GameMode, InventoryEntry, SurvivalSnapshot, UtilityResult, AIR,
};

pub(super) fn device(id: u64, kind: Kind, origin: [i32; 3]) -> Equipment {
    Equipment {
        id,
        revision: 3,
        kind,
        origin,
        axis: 0,
        pipe_ends: None,
        tank_size: None,
        column_design: None,
        contents: vec![],
        internal_energy_j: 0.,
        enabled: false,
        unit_enabled: false,
        utility: kind.initial_utility(),
        opening: 1.,
        pump_reversed: false,
        thermal: None,
        reading: None,
    }
}

fn scene() -> Session {
    let mut s = Session::default();
    let m = &mut s.model;
    m.ready = true;
    m.hp = 100;
    m.player_id = 4;
    m.calendar = Some((GameMode::Survival, Default::default()));
    m.survival = Some(Box::new(SurvivalSnapshot {
        utility: None,
        craft: None,
        life: Default::default(),
        needs: Default::default(),
        remains: vec![],
        death_cause: None,
    }));
    m.body.position = [5.5, 3., 8.5];
    assert!(m.terrain.apply_chunk([0; 3], &[AIR; 4096]));
    s
}

fn sample(status: &str) -> EquipmentReading {
    EquipmentReading {
        temperature_k: None,
        pressure_pa: None,
        volume_m3: 0.,
        capacity_m3: 0.,
        flow_m3_s: 0.,
        status: status.into(),
        thermal: None,
    }
}

#[test]
fn offline_session_can_aim_but_cannot_create_controls_or_submit() {
    let mut s = scene();
    let d = device(1, Kind::Generator, [5, 3, 5]);
    let view = View {
        yaw: 0.,
        pitch: (0.5 - exa_simulation::EYE_HEIGHT).atan2(3.),
    };
    s.model.terrain.equipment.insert(d.id, d.clone());
    assert_eq!(s.equipment_target(view.yaw, view.pitch), Some(&d));
    assert!(s.equipment_target(2., view.pitch).is_none());
    let target = Target {
        scope: Scope::default(),
        id: d.id,
        revision: d.revision,
    };
    let mut state = State::default();
    let p = state.panel(&s, target, &d, view).unwrap();
    assert!(p.controls.is_none() && p.confirmation.is_none());
    let stale = Controls::new(target.scope, &d, &[]).toggle().unwrap();
    assert!(state.apply(&mut s, view, stale).is_err());
    assert_eq!(s.utility_status(), &UtilityStatus::Idle);
}

#[test]
fn virtual_controller_drops_scope_on_blur_and_refuses_an_unopened_or_closed_page() {
    use crate::{controller::Ui, input, settings::Startup, Controller};
    use std::path::PathBuf;

    let root = std::env::var_os("EXA_HOST_TEST_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        PathBuf::from,
    );
    let dir = root.join(format!("utility-demo-{}", std::process::id()));
    let start = Startup::resolve(["--demo"], &dir, Some(&dir), |_| None).unwrap();
    let (mut game, _) = Controller::open(&start, input::Mode::Virtual).unwrap();
    let _ = game.focus(true);
    let scope = game.frame().scope;
    let d = device(1, Kind::WaterPurifier, [1, 1, 1]);
    let old = Controls::new(scope, &d, &[]).collect(3).unwrap();
    assert_eq!(game.apply_utility(old), Err(CommandError::Unavailable));
    let _ = game.focus(false);
    assert_ne!(game.frame().scope, scope);
    assert!(game.utility_panel().is_none());
    let _ = game.focus(true);
    // Offline roaming has no E target. Switching UI directly cannot grant inspection access.
    let _ = game.set_ui(Ui {
        panel: input::Panel::Inspection,
        ..Ui::default()
    });
    assert!(game.inspection_target().is_none());
    assert!(game.utility_panel().is_none());
    let _ = game.set_ui(Ui::default());
    assert_eq!(game.apply_utility(old), Err(CommandError::Unavailable));
    assert_eq!(game.utility_status(), &UtilityStatus::Idle);
}

#[test]
fn close_release_and_world_reset_clear_local_feedback_and_reject_expired_buttons() {
    let mut host = Host::default();
    let d = device(1, Kind::Generator, [1, 1, 1]);
    let action = Controls::new(host.scope, &d, &[]).toggle().unwrap();
    for close in [
        Host::close_utility,
        Host::release_controls,
        Host::reset_world,
    ] {
        host.utility.error = Some("操作已过期".into());
        assert_eq!(
            host.apply_utility(View::default(), action),
            Err(CommandError::Stale)
        );
        assert!(
            host.utility.error.as_deref() == Some("操作已过期"),
            "Wrong expired operation error"
        );
        close(&mut host);
        assert!(host.utility.error.is_none());
        assert!(host.utility.active.is_none());
    }
}

#[test]
fn displayed_device_login_life_scope_and_inventory_are_pinned_but_production_continues() {
    let mut s = scene();
    s.model.inventory.slots[12] = Some(InventoryEntry {
        item_id: "exa:wood".into(),
        quantity: 2,
        instance: None,
    });
    let scope = Scope::default();
    let mut d = device(9, Kind::WaterPurifier, [1, 2, 3]);
    let snapshot = Snapshot::read(&s, scope, &d);
    d.utility = Some(UtilityInventory::DrinkingWater(6));
    assert!(snapshot.matches(&s, scope, &d));
    assert!(!snapshot.matches(&s, Scope::default(), &d));
    for change in [
        (|d: &mut Equipment| d.id += 1) as fn(&mut Equipment),
        |d| d.revision += 1,
        |d| d.origin[0] += 1,
        |d| d.enabled = true,
        |d| d.kind = Kind::Generator,
    ] {
        let mut changed = d.clone();
        change(&mut changed);
        assert!(!snapshot.matches(&s, scope, &changed));
    }
    for change in [
        (|s: &mut Session| s.generation += 1) as fn(&mut Session),
        |s| s.model.player_id += 1,
        |s| s.model.survival.as_mut().unwrap().life.generation += 1,
        |s| s.model.inventory.revision += 1,
        |s| s.model.inventory.slots.swap(12, 13),
        |s| s.model.inventory.slots[12].as_mut().unwrap().quantity -= 1,
    ] {
        let current = Snapshot::read(&s, scope, &d);
        change(&mut s);
        assert!(!current.matches(&s, scope, &d));
        s.model.inventory = current.bag;
    }
}

#[test]
fn live_zero_missing_fault_and_status_only_machines_are_distinct() {
    let s = scene();
    let mut d = device(1, Kind::Tank, [5, 3, 5]);
    assert_eq!(Meters::read(&s, &d).instruments.liquid_m3, None);
    d.reading = Some(EquipmentReading {
        capacity_m3: 4.,
        ..sample("idle")
    });
    let live = Meters::read(&s, &d).instruments;
    assert_eq!(live.liquid_m3, Some((0., 4.)));
    assert_eq!(live.flow_m3_s, Some(0.));
    let reading = d.reading.as_mut().unwrap();
    reading.volume_m3 = 0.000_001;
    reading.flow_m3_s = -0.1;
    assert_eq!(Meters::read(&s, &d).instruments.flow_m3_s, Some(-0.1));
    d.reading.as_mut().unwrap().status = "暂停：供电不足。".into();
    let paused = Meters::read(&s, &d).instruments;
    assert!(paused.status.contains("供电不足"), "Missing power shortage");
    assert!(paused.liquid_m3.is_none() && paused.flow_m3_s.is_none());
    let mut d = device(2, Kind::WaterPurifier, [5, 3, 5]);
    d.enabled = true;
    d.utility = Some(UtilityInventory::DrinkingWater(7));
    d.reading = Some(sample("flowing"));
    let machine = Meters::read(&s, &d);
    assert_eq!(machine.enabled, Some(true));
    assert_eq!(machine.stock, Some(UtilityInventory::DrinkingWater(7)));
    assert_eq!(machine.instruments.flow_m3_s, None);
}

#[test]
fn six_faces_and_preview_use_real_session_hints_without_publishing_a_device() {
    let mut s = scene();
    let mut cable = device(1, Kind::Cable, [5, 3, 5]);
    cable.reading = Some(sample("线路状态"));
    let devices = &mut s.model.terrain.equipment;
    devices.insert(1, cable.clone());
    for face in 0..6_u8 {
        let delta = exa_simulation::equipment::face_normal(face).unwrap();
        let origin = std::array::from_fn(|i| cable.origin[i] + delta[i]);
        let kind = if face == 0 {
            Kind::Generator
        } else {
            Kind::Cable
        };
        let id = u64::from(face) + 2;
        devices.insert(id, device(id, kind, origin));
    }
    let meters = Meters::read(&s, &cable);
    assert_eq!(meters.wire_faces, 0b11_1111);
    assert_eq!(meters.enabled, None);
    let mut state = State::default();
    let hints = state.hints.get(&s, &cable, false).unwrap();
    assert!(
        hints.power.contains("同网可见 1 台发电机"),
        "Wrong visible generator count"
    );
    assert!(
        hints.server_status.as_deref() == Some("线路状态"),
        "Missing server line status"
    );
    let preview = device(1, Kind::WaterPurifier, [7, 3, 5]);
    let ghost = state.preview.get(&s, &preview, true).unwrap();
    assert!(
        ghost.water.as_deref().unwrap().contains("未接罐"),
        "Missing disconnected tank warning"
    );
    assert!(ghost.server_status.is_none());
    assert_eq!(s.model.terrain.equipment.get(&1), Some(&cable));
    s.model.terrain.equipment.remove(&2);
    s.model.equipment_revision += 1;
    let hints = state.hints.get(&s, &cable, false).unwrap();
    assert!(
        hints.power.contains("未见发电机"),
        "Missing generator warning"
    );
    s.model.calendar = Some((GameMode::Sandbox, Default::default()));
    let hints = state.hints.get(&s, &cable, false).unwrap();
    assert!(
        hints.power.contains("测试动力"),
        "Missing test power notice"
    );
}

#[test]
fn pending_blocks_other_devices_but_finished_and_unknown_belong_to_the_sent_device() {
    let pending = UtilityStatus::Pending {
        id: 4,
        request_id: 8,
    };
    assert_eq!(visible_status(&pending, 5), Some(&pending));
    assert!(visible_status(&UtilityStatus::Idle, 4).is_none());
    for status in [
        UtilityStatus::Finished(UtilityResult {
            id: 4,
            request_id: 8,
            success: false,
            message: "设备已变化，请重试。".into(),
        }),
        UtilityStatus::Superseded {
            id: 4,
            request_id: 8,
        },
    ] {
        assert_eq!(visible_status(&status, 4), Some(&status));
        assert_eq!(visible_status(&status, 5), None);
    }
}

mod online;
