use super::{control::Control, *};
use exa_protocol::{
    AssemblyStatus, CharacterLife, ControlState, EquipmentReading, HeatControlMode, ReadingQuality,
    ThermalReading,
};

mod online;

fn device(kind: Kind) -> Equipment {
    Equipment {
        id: 22,
        revision: 7,
        kind,
        origin: [1, 3, -4],
        axis: 0,
        pipe_ends: None,
        tank_size: None,
        column_design: None,
        utility: kind.initial_utility(),
        contents: vec![],
        internal_energy_j: 0.,
        enabled: false,
        unit_enabled: false,
        opening: 1.,
        pump_reversed: false,
        thermal: kind.has_thermal_control().then(ThermalSettings::default),
        reading: None,
    }
}

fn panel<'a>(d: &'a Equipment, c: &'a Control) -> Inspection<'a> {
    Inspection {
        stamp: Stamp {
            target: Target {
                id: d.id,
                revision: d.revision,
                scope: Scope::default(),
            },
            view: View::default(),
            edit: 0,
        },
        name: "",
        device: d,
        supporting_pipe: false,
        draft: c.draft.as_ref(),
        feedback: &c.feedback,
        assembly: Assembly::Idle,
        error: "",
    }
}

#[test]
fn actions_bind_target_revision_scope_view_and_local_edit() {
    let d = device(Kind::Pump);
    let c = Control::new(&d);
    let mut p = panel(&d, &c);
    let a = p.reverse_pump().unwrap();
    assert!(p.accepts(&a));
    assert_eq!(a.operation, Operation::Change(Change::Reverse(true)));
    assert!(p.valve(0.).is_none() && p.toggle_unit().is_none());
    let original = p.stamp;
    p.stamp.target.id += 1;
    assert!(!p.accepts(&a));
    p.stamp = original;
    p.stamp.target.revision += 1;
    assert!(!p.accepts(&a));
    p.stamp = original;
    p.stamp.target.scope = Scope::default();
    assert!(!p.accepts(&a));
    p.stamp = original;
    p.stamp.view.yaw += 0.1;
    assert!(!p.accepts(&a));
    p.stamp = original;
    p.stamp.edit += 1;
    assert!(!p.accepts(&a));
    assert!(!Change::Reverse(true).send(&mut Session::default(), original));
}

#[test]
fn wrong_target_life_and_session_cannot_reuse_the_page() {
    let mut host = Host::default();
    let mut d = device(Kind::Valve);
    let owner = host.boundary();
    let state = State {
        owner,
        id: d.id,
        kind: d.kind,
        edit: 0,
        control: Control::new(&d),
        check: None,
    };
    assert!(state.matches(owner, &d));
    let mut next = owner;
    next.generation += 1;
    assert!(!state.matches(next, &d));
    next = owner;
    next.life = Some(CharacterLife {
        generation: 2,
        died_at: None,
    });
    assert!(!state.matches(next, &d));
    d.id += 1;
    assert!(!state.matches(owner, &d));
    d.id -= 1;
    d.kind = Kind::Pump;
    assert!(!state.matches(owner, &d));
    host.inspection = Some(state);
    host.release_controls();
    assert!(host.inspection.is_none());
}

#[test]
fn valve_rejects_bad_fraction_and_requires_new_matching_revision() {
    let mut d = device(Kind::Valve);
    let mut c = Control::new(&d);
    let p = panel(&d, &c);
    for v in [f64::NAN, f64::INFINITY, -0.1, 1.1, 1.] {
        assert!(p.valve(v).is_none());
    }
    for v in [0., 0.25, 0.5, 0.75] {
        assert!(p.accepts(&p.valve(v).unwrap()));
    }
    let now = Instant::now();
    let change = Change::Valve(0.25);
    c.sent(d.revision, change.clone(), None, now);
    assert!(panel(&d, &c).valve(0.5).is_none());
    d.opening = 0.25;
    c.observe(&d, now);
    d.revision -= 1;
    c.observe(&d, now);
    assert_eq!(c.feedback, Feedback::Sent(change.clone()));
    d.revision += 2;
    c.observe(&d, now);
    assert_eq!(c.feedback, Feedback::Confirmed(change.clone()));
    d.opening = 0.5;
    c.sent(d.revision, change.clone(), None, now);
    d.revision += 1;
    c.observe(&d, now);
    assert_eq!(c.feedback, Feedback::Conflict(change));
}

#[test]
fn timeout_is_strict_and_late_updates_do_not_acknowledge_again() {
    let now = Instant::now();
    let mut d = device(Kind::Pump);
    let mut c = Control::new(&d);
    let change = Change::Pump(true);
    c.sent(d.revision, change.clone(), None, now);
    c.observe(&d, now + WAIT);
    assert!(panel(&d, &c).toggle_pump().is_none());
    c.observe(&d, now + WAIT + Duration::from_millis(1));
    assert_eq!(c.feedback, Feedback::Unconfirmed(change.clone()));
    d.revision += 1;
    d.enabled = true;
    c.observe(&d, now + WAIT * 2);
    assert_eq!(c.feedback, Feedback::Unconfirmed(change));
    assert!(panel(&d, &c).toggle_pump().is_some());
}

#[test]
fn thermal_modes_validate_both_parameters_and_retain_stale_draft() {
    let mut d = device(Kind::HeatExchanger);
    let mut c = Control::new(&d);
    for mode in [
        HeatControlMode::Off,
        HeatControlMode::Manual,
        HeatControlMode::OutletTemperature,
    ] {
        let settings = |duty_fraction, target_temperature_k| ThermalSettings {
            mode,
            duty_fraction,
            target_temperature_k,
        };
        let p = panel(&d, &c);
        for bad in [
            settings(-0.01, 300.),
            settings(1.01, 300.),
            settings(0., 249.),
            settings(1., 601.),
            settings(f64::NAN, 300.),
            settings(0., f64::INFINITY),
        ] {
            assert!(p.edit_thermal(bad).is_none());
        }
        for good in [settings(0., 250.), settings(1., 600.)] {
            assert!(p.accepts(&p.edit_thermal(good).unwrap()));
        }
        let next = settings(0.25, 365.);
        c.load(d.revision, next.clone());
        let change = Change::Thermal(next.clone());
        assert_eq!(
            panel(&d, &c).apply_thermal().unwrap().operation,
            Operation::Change(change.clone())
        );
        let now = Instant::now();
        c.sent(d.revision, change.clone(), d.thermal.clone(), now);
        assert!(panel(&d, &c).reload_thermal().is_none());
        d.revision += 1;
        d.thermal = Some(next);
        c.observe(&d, now);
        assert_eq!(c.feedback, Feedback::Confirmed(change));
        assert_eq!(c.draft.as_ref().unwrap().revision, d.revision);
    }
    d.revision += 1;
    d.thermal = Some(ThermalSettings::default());
    let p = panel(&d, &c);
    assert!(p.apply_thermal().is_none() && p.reload_thermal().is_some());
    assert_eq!(p.draft.unwrap().settings.target_temperature_k, 365.);
}

#[test]
fn unit_confirmation_only_carries_current_draft_across_unchanged_settings() {
    let now = Instant::now();
    for (stale, changed, accepted) in [
        (false, false, true),
        (true, false, true),
        (false, true, true),
        (false, false, false),
    ] {
        let mut d = device(Kind::Reboiler);
        let mut c = Control::new(&d);
        c.draft.as_mut().unwrap().settings.target_temperature_k = 368.;
        d.revision += u64::from(stale);
        assert!(panel(&d, &c).toggle_unit().is_some());
        c.sent(d.revision, Change::Unit(true), d.thermal.clone(), now);
        assert!(panel(&d, &c).toggle_unit().is_none());
        d.revision += 1;
        d.unit_enabled = accepted;
        if changed {
            d.thermal.as_mut().unwrap().duty_fraction = 0.75;
        }
        c.observe(&d, now);
        let p = panel(&d, &c);
        assert_eq!(p.draft.unwrap().settings.target_temperature_k, 368.);
        assert_eq!(p.apply_thermal().is_some(), accepted && !stale && !changed);
        assert_eq!(matches!(p.feedback, Feedback::Conflict(_)), !accepted);
    }
}

#[test]
fn reports_follow_current_master_kind_revision_and_invalidation() {
    let started = Instant::now();
    for kind in [Kind::HeatExchanger, Kind::Column, Kind::RefluxColumn] {
        let mut d = device(kind);
        let check = Check {
            revision: d.revision,
            started,
        };
        let mut report = AssemblyReport {
            master_id: d.id,
            master_kind: kind,
            request_id: 4,
            status: AssemblyStatus::Rejected,
            message: String::new(),
            lines: vec![],
        };
        let late = started + WAIT;
        assert_eq!(check.observe(&d, None, started), Assembly::Waiting);
        assert_eq!(check.observe(&d, None, late), Assembly::Retry);
        for status in [AssemblyStatus::Rejected, AssemblyStatus::Stale] {
            report.status = status;
            assert_eq!(
                check.observe(&d, Some(&report), late),
                Assembly::Report(&report)
            );
        }
        report.master_id += 1;
        let invalid = Assembly::Invalidated;
        assert_eq!(check.observe(&d, Some(&report), late), invalid);
        report.master_id -= 1;
        report.master_kind = Kind::Pump;
        assert_eq!(check.observe(&d, Some(&report), late), invalid);
        report.master_kind = kind;
        d.revision += 1;
        assert_eq!(check.observe(&d, Some(&report), late), invalid);
    }
}

#[test]
fn gauges_suppress_placeholder_zeroes_and_keep_small_liquid_amounts() {
    let mut d = device(Kind::Tank);
    assert!(Instruments::read(&d).liquid_m3.is_none());
    d.reading = Some(EquipmentReading {
        temperature_k: None,
        pressure_pa: Some(101325.),
        volume_m3: 0.00025,
        capacity_m3: 5.,
        flow_m3_s: 0.,
        status: "idle".into(),
        thermal: None,
    });
    let v = Instruments::read(&d);
    assert_eq!(v.liquid_m3, Some((0.00025, 5.)));
    assert_eq!(v.flow_m3_s, Some(0.));
    assert_eq!(v.temperature_k, None);
    for status in ["暂停：故障", "未知"] {
        d.reading.as_mut().unwrap().status = status.into();
        let v = Instruments::read(&d);
        assert_eq!(v.status, status);
        assert_eq!(
            (v.flow_m3_s, v.liquid_m3, v.pressure_pa),
            (None, None, None)
        );
    }
    d.reading.as_mut().unwrap().status = "idle".into();
    d.reading.as_mut().unwrap().volume_m3 = 6.;
    assert!(Instruments::read(&d).liquid_m3.is_none());
    for kind in [Kind::Generator, Kind::Column, Kind::PipeRack] {
        d.kind = kind;
        assert!(Instruments::read(&d).pressure_pa.is_none());
    }
}

#[test]
fn heat_passages_are_independent_and_no_flow_differs_from_missing() {
    let mut d = device(Kind::HeatExchanger);
    d.reading = Some(EquipmentReading {
        temperature_k: None,
        pressure_pa: None,
        volume_m3: 0.,
        capacity_m3: 0.,
        flow_m3_s: 0.,
        status: "idle".into(),
        thermal: Some(ThermalReading {
            vapor_fraction: None,
            liquid_moles: [0.; 2],
            vapor_moles: [0.; 2],
            heat_w: -400.,
            inlet_temperature_k: [Some(350.), Some(290.)],
            outlet_temperature_k: [None, Some(310.)],
            flow_m3_s: [0.1, -0.1],
            quality: ReadingQuality::Available,
            control_state: ControlState::Limited,
            sampled_at_tick: 23,
        }),
    });
    let c = Control::new(&d);
    let p = panel(&d, &c);
    let circuits: Vec<_> = p.ports().map(|port| port.circuit).collect();
    assert_eq!(circuits, [0, 0, 1, 1]);
    let v = p.instruments();
    assert!(v.flow_m3_s.is_none());
    assert_eq!(v.thermal.unwrap().flow_m3_s, [0.1, -0.1]);
    for quality in [ReadingQuality::NoFlow, ReadingQuality::Unavailable] {
        d.reading
            .as_mut()
            .unwrap()
            .thermal
            .as_mut()
            .unwrap()
            .quality = quality;
        assert_eq!(
            Instruments::read(&d).thermal.is_some(),
            quality == ReadingQuality::NoFlow
        );
    }
}
