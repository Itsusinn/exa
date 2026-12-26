use super::equilibrium::bubble;
use super::*;

#[test]
fn rigorous_binary_column_separates_and_independently_closes_mesh() {
    let started = Instant::now();
    let mut result = solve(&DistillationSpec::default(), &AtomicBool::new(false)).unwrap();
    eprintln!("default binary column: xD={:.10}, xB={:.10}, Qc={:.6} W, Qr={:.6} W, iterations={}, elapsed={:?}", result.distillate_butane_fraction, result.bottoms_butane_fraction, result.condenser_duty_w, result.reboiler_duty_w, result.iterations, started.elapsed());
    assert!(result.distillate_butane_fraction > 0.75, "{result:?}");
    assert!(result.bottoms_butane_fraction < 0.25);
    assert!(result.condenser_duty_w > 0.0 && result.reboiler_duty_w > 0.0);
    assert!(
        result.stages.first().unwrap().temperature_k < result.stages.last().unwrap().temperature_k
    );
    audit(&mut result, &AtomicBool::new(false)).unwrap();
    result.stages[2].liquid_mol_s *= 1.01;
    assert!(audit(&mut result, &AtomicBool::new(false)).is_err());
}

#[test]
fn independent_audit_refuses_nonfinite_streams_and_tampered_physical_outputs() {
    let cancel = AtomicBool::new(false);
    let baseline = solve(&DistillationSpec::default(), &cancel).unwrap();
    for change in [
        |r: &mut DistillationResult| r.bottoms_mol_s = f64::NAN,
        |r: &mut DistillationResult| r.reboiler_duty_w += 10.0,
        |r: &mut DistillationResult| r.stages[1].vapor_butane_fraction += 0.01,
        |r: &mut DistillationResult| r.condenser_temperature_k += 1.0,
    ] {
        let mut changed = baseline.clone();
        change(&mut changed);
        assert!(audit(&mut changed, &cancel).is_err());
    }
}

#[test]
fn feed_scale_changes_flows_and_duties_not_equilibrium() {
    let cancel = AtomicBool::new(false);
    let base = solve(&DistillationSpec::default(), &cancel).unwrap();
    let scaled = solve(
        &DistillationSpec {
            feed_mol_s: 7.0,
            ..Default::default()
        },
        &cancel,
    )
    .unwrap();
    assert!((base.distillate_butane_fraction - scaled.distillate_butane_fraction).abs() < 1e-10);
    assert!((scaled.reboiler_duty_w / base.reboiler_duty_w - 7.0).abs() < 1e-8);
}

#[test]
fn distinct_feed_and_tray_designs_close_and_cancellation_never_returns_a_result() {
    let cancel = AtomicBool::new(false);
    for (trays, feed_tray, reflux_ratio, temperature) in [
        (2, 1, 2.0, 320.0),
        (3, 3, 2.0, 320.0),
        (8, 4, 3.0, 340.0),
        (12, 6, 4.0, 330.0),
    ] {
        let spec = DistillationSpec {
            trays,
            feed_tray,
            reflux_ratio,
            feed_temperature_k: temperature,
            ..Default::default()
        };
        let result = solve(&spec, &cancel).unwrap();
        assert_eq!(result.stages.len(), usize::from(trays) + 1);
        assert!(result.max_component_residual_mol_s < 2e-8);
    }
    assert_eq!(
        solve(&DistillationSpec::default(), &AtomicBool::new(true)).unwrap_err(),
        "cancelled"
    );
    assert!(solve(
        &DistillationSpec {
            feed_mol_s: f64::NAN,
            ..Default::default()
        },
        &cancel
    )
    .is_err());
    assert!(solve(
        &DistillationSpec {
            pressure_pa: 100_000.0,
            ..Default::default()
        },
        &cancel
    )
    .is_err());
    assert!(solve(
        &DistillationSpec {
            pressure_pa: 2_000_000.0,
            ..Default::default()
        },
        &cancel
    )
    .is_err());
}

#[test]
fn higher_reflux_improves_separation_and_cancellation_is_checked_inside_properties() {
    let cancel = AtomicBool::new(false);
    let low = solve(&DistillationSpec::default(), &cancel).unwrap();
    let high = solve(
        &DistillationSpec {
            reflux_ratio: 4.0,
            ..Default::default()
        },
        &cancel,
    )
    .unwrap();
    assert!(high.distillate_butane_fraction > low.distillate_butane_fraction);
    assert!(high.reboiler_duty_w > low.reboiler_duty_w);
    let budget = Budget {
        cancel: &cancel,
        started: Instant::now(),
    };
    bubble(400_000.0, 0.5, &budget).unwrap();
    cancel.store(true, Ordering::Relaxed);
    assert_eq!(bubble(400_000.0, 0.5, &budget).unwrap_err(), "cancelled");
}

#[test]
fn audit_recomputes_residuals_and_rejects_in_range_changes_without_writing() {
    let cancel = AtomicBool::new(false);
    let baseline = solve(&DistillationSpec::default(), &cancel).unwrap();
    let mut reported = baseline.clone();
    reported.max_component_residual_mol_s = 1.0;
    reported.max_energy_residual_w = 2.0;
    reported.max_equilibrium_residual = 3.0;
    for change in [
        |r: &mut DistillationResult| r.spec.feed_temperature_k += 1.0,
        |r: &mut DistillationResult| r.spec.feed_tray += 1,
        |r: &mut DistillationResult| r.bottoms_butane_fraction += 0.01,
        |r: &mut DistillationResult| {
            // Equal offsets cancel in the overall energy balance.
            r.condenser_duty_w += 10.0;
            r.reboiler_duty_w += 10.0;
        },
    ] {
        let mut changed = reported.clone();
        change(&mut changed);
        assert!(changed.valid());
        let before = changed.clone();
        let error = audit(&mut changed, &cancel).unwrap_err();
        assert!(
            error.starts_with("independent MESH audit failed:"),
            "{error}"
        );
        assert_eq!(changed, before);
    }

    audit(&mut reported, &cancel).unwrap();
    assert_eq!(reported, baseline);
}

#[test]
fn audit_rejects_a_dry_tray_and_prioritizes_cancellation() {
    let cancel = AtomicBool::new(false);
    let mut report = solve(&DistillationSpec::default(), &cancel).unwrap();
    report.stages[0].vapor_mol_s = 0.0;
    assert!(report.valid());
    let before = report.clone();
    assert_eq!(
        audit(&mut report, &cancel).unwrap_err(),
        "invalid reported stage flows"
    );
    assert_eq!(report, before);
    cancel.store(true, Ordering::Relaxed);
    assert_eq!(audit(&mut report, &cancel).unwrap_err(), "cancelled");
    assert_eq!(report, before);
}

#[test]
fn bubble_rejects_trace_and_nonfinite_compositions() {
    let cancel = AtomicBool::new(false);
    let budget = Budget::new(&cancel);
    for x in [0.0, 1e-13, 1.0 - 1e-13, 1.0, f64::NAN] {
        assert_eq!(
            bubble(400_000.0, x, &budget).unwrap_err(),
            "column composition reached the trace-component numerical boundary"
        );
    }
}
