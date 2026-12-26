use super::data::{normalize, properties, pure_component, R};
use super::pr78::evaluations;
use super::saturation::{pure_coexistence, saturation_pressure, saturation_temperature};
use super::*;
use exa_model::MaterialAmount;

fn close(actual: f64, expected: f64, relative: f64) {
    assert!(
        (actual - expected).abs() <= relative * expected.abs().max(1.0),
        "{actual} != {expected}"
    );
}

#[test]
fn matches_unchanged_java_pr78_kernel_fixture() {
    for row in include_str!("../../assets/thermo/pr78-java-oracle.csv")
        .lines()
        .skip(1)
    {
        let columns: Vec<&str> = row.split(',').collect();
        let number = |i: usize| columns[i].parse::<f64>().unwrap();
        let (t, p, x0) = (number(0), number(1), number(2));
        let x = [x0, 1.0 - x0];
        let roots = evaluations(t, p, x).unwrap();
        let e = if columns[3] == "LIQUID" {
            roots[0]
        } else {
            *roots.last().unwrap()
        };
        close(e.volume * p / (R * t), number(4), 3e-11);
        close(e.ln_phi[0], number(5), 3e-10);
        close(e.ln_phi[1], number(6), 3e-10);
        let ideal_h: f64 = properties()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, property)| {
                let dt = t - property.ideal_gas_cp.reference_kelvin;
                x[i] * property
                    .ideal_gas_cp
                    .coefficients
                    .iter()
                    .enumerate()
                    .map(|(j, c)| c * dt.powi(j as i32 + 1) / (j + 1) as f64)
                    .sum::<f64>()
            })
            .sum();
        close(e.enthalpy - ideal_h, number(7), 3e-10);
    }
}

#[test]
fn phase_balance_fugacity_and_inverse_solutions() {
    let n = [500.0, 500.0];
    let temperature = 320.0;
    let pressure = 277_509.9900520067;
    let two_phase = tp(temperature, pressure, n).unwrap();
    let liquid = two_phase.liquid.as_ref().expect("binary liquid");
    let vapor = two_phase.vapor.as_ref().expect("binary vapor");
    let x = normalize(liquid.amounts).unwrap().0;
    let y = normalize(vapor.amounts).unwrap().0;
    let l = evaluations(temperature, pressure, x).unwrap()[0];
    let v = *evaluations(temperature, pressure, y)
        .unwrap()
        .last()
        .unwrap();
    for i in 0..2 {
        close(liquid.amounts[i] + vapor.amounts[i], n[i], 1e-12);
        close(x[i].ln() + l.ln_phi[i], y[i].ln() + v.ln_phi[i], 2e-9);
    }
    let h = ph(pressure, two_phase.enthalpy_j, n).unwrap();
    close(h.temperature_k, temperature, 2e-6);
    let u = uv(two_phase.internal_energy_j, two_phase.volume_m3, n).unwrap();
    close(u.temperature_k, temperature, 2e-6);
    close(u.pressure_pa, pressure, 3e-6);
    close(u.volume_m3, two_phase.volume_m3, 1e-8);
}

#[test]
fn pure_latent_heat_and_rigid_vessel_coexistence() {
    for component in 0..2 {
        let mut n = [0.0; 2];
        n[component] = 1000.0;
        let p = saturation_pressure(330.0, component).unwrap().unwrap();
        let low = pure_coexistence(330.0, p, n, 0.2).unwrap();
        let high = pure_coexistence(330.0, p, n, 0.8).unwrap();
        assert!(high.enthalpy_j - low.enthalpy_j > 1e7);
        for initial in [low, high] {
            let by_ph = ph(p, initial.enthalpy_j, n).unwrap();
            close(by_ph.temperature_k, 330.0, 1e-9);
            close(by_ph.vapor_fraction(), initial.vapor_fraction(), 1e-8);
            let by_uv = uv(initial.internal_energy_j, initial.volume_m3, n).unwrap();
            close(by_uv.temperature_k, 330.0, 2e-6);
            close(by_uv.vapor_fraction(), initial.vapor_fraction(), 2e-6);
        }
    }
}

#[test]
fn dense_liquid_and_dilute_gas_uv_are_not_lost_between_temperature_grid_points() {
    for amounts in [[1000.0, 0.0], [0.0, 1000.0], [500.0, 500.0]] {
        for (t, p) in [(301.234, 1_234_567.0), (350.125, 1.0), (399.0, 50_000.0)] {
            let initial = tp(t, p, amounts).unwrap();
            let recovered = uv(initial.internal_energy_j, initial.volume_m3, amounts).unwrap();
            close(recovered.temperature_k, t, 1e-7);
            close(recovered.pressure_pa, p, 2e-6);
            close(recovered.volume_m3, initial.volume_m3, 1e-8);
            close(recovered.internal_energy_j, initial.internal_energy_j, 3e-9);
        }
    }
}

#[test]
fn rigid_vessel_fixture_and_repeated_heat_input() {
    let volume = std::f64::consts::PI * 0.9 * 0.9 * 2.8;
    let amounts = [1000.0, 1000.0];
    let initial = tv(320.0, volume, amounts).unwrap();
    assert!(initial.liquid.is_some() && initial.vapor.is_some());
    eprintln!(
        "thermal fixture T={} K P={} Pa U={} J vapor={}",
        initial.temperature_k,
        initial.pressure_pa,
        initial.internal_energy_j,
        initial.vapor_fraction()
    );
    let start = std::time::Instant::now();
    let mut final_state = initial.clone();
    for step in 1..=10 {
        let target = initial.internal_energy_j + f64::from(step) * 100_000.0;
        final_state = uv(target, volume, amounts).unwrap();
        close(final_state.internal_energy_j, target, 3e-7);
        close(final_state.volume_m3, volume, 1e-8);
        assert!(final_state.temperature_k > initial.temperature_k);
    }
    eprintln!(
        "10 bounded UV heat steps: {:?}; final T={} K P={} Pa vapor={}",
        start.elapsed(),
        final_state.temperature_k,
        final_state.pressure_pa,
        final_state.vapor_fraction()
    );
}

#[test]
fn thermodynamic_identity_scaling_and_capability_errors() {
    let a = tp(350.0, 100_000.0, [2.0, 3.0]).unwrap();
    let b = tp(350.0, 100_000.0, [20.0, 30.0]).unwrap();
    close(
        a.enthalpy_j,
        a.internal_energy_j + a.pressure_pa * a.volume_m3,
        1e-12,
    );
    close(b.internal_energy_j, 10.0 * a.internal_energy_j, 1e-12);
    close(b.volume_m3, 10.0 * a.volume_m3, 1e-12);
    assert!(tp(280.0, 100_000.0, [1.0, 1.0]).is_err());
    assert!(tp(350.0, 3e6, [1.0, 1.0]).is_err());
    assert!(tp(350.0, 1e5, [0.0, 0.0]).is_err());
    assert!(uv(f64::NAN, 1.0, [1.0, 0.0]).is_err());
    assert!(tv(330.0, 1e-10, [1.0, 1.0]).is_err());
    assert!(amounts_from_materials(&[MaterialAmount {
        material: "icheme:water".into(),
        moles: 1.0
    }])
    .is_err());
}

#[test]
fn supported_envelope_includes_endpoints_and_rejects_adjacent_values() {
    let n = [1.0, 0.0];
    for t in [MIN_TEMPERATURE_K, MAX_TEMPERATURE_K] {
        for p in [MIN_PRESSURE_PA, MAX_PRESSURE_PA] {
            let state = tp(t, p, n).unwrap();
            assert_eq!((state.temperature_k, state.pressure_pa), (t, p));
        }
    }
    for t in [
        MIN_TEMPERATURE_K.next_down(),
        MAX_TEMPERATURE_K.next_up(),
        f64::NAN,
    ] {
        assert!(tp(t, 1e5, n).is_err());
        assert!(tv(t, 1.0, n).is_err());
    }
    for p in [
        MIN_PRESSURE_PA.next_down(),
        MAX_PRESSURE_PA.next_up(),
        f64::INFINITY,
    ] {
        assert!(tp(330.0, p, n).is_err());
        assert!(ph(p, 0.0, n).is_err());
    }
}

#[test]
fn material_aggregation_preserves_trace_components_and_rejects_overflow() {
    let butane = |moles| MaterialAmount {
        material: BUTANE_MATERIAL.into(),
        moles,
    };
    let pentane = MaterialAmount {
        material: PENTANE_MATERIAL.into(),
        moles: 1e-20,
    };
    let n = amounts_from_materials(&[butane(0.75), pentane, butane(0.25)]).unwrap();
    assert_eq!(n, [1.0, 1e-20]);
    assert_eq!(
        amounts_from_materials(&materials_from_amounts(n)).unwrap(),
        n
    );
    for mixture in [n, [n[1], n[0]]] {
        assert_eq!(pure_component(normalize(mixture).unwrap().0), None);
    }
    assert_eq!(
        amounts_from_materials(&[butane(f64::MAX), butane(f64::MAX)]).unwrap_err(),
        "material amount overflow"
    );
    for invalid in [-1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            amounts_from_materials(&[butane(invalid)]).unwrap_err(),
            "invalid material amount"
        );
    }
}

#[test]
fn invalid_inventories_and_inverse_targets_are_rejected() {
    for n in [
        [-1.0, 2.0],
        [0.0; 2],
        [f64::MAX; 2],
        [1.0, f64::NAN],
        [f64::INFINITY, 1.0],
    ] {
        for result in [
            tp(330.0, 1e5, n),
            tv(330.0, 1.0, n),
            ph(1e5, 0.0, n),
            uv(0.0, 1.0, n),
        ] {
            assert_eq!(
                result.unwrap_err(),
                "thermodynamic solve requires positive finite material"
            );
        }
    }
    let n = [1.0, 0.0];
    for volume in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            tv(330.0, volume, n).unwrap_err(),
            "positive finite vessel volume required"
        );
        assert_eq!(
            uv(0.0, volume, n).unwrap_err(),
            "finite energy and positive finite volume required"
        );
    }
    assert_eq!(
        tv(330.0, 1e-10, n).unwrap_err(),
        "vessel volume below PR78 covolume"
    );
    assert_eq!(
        ph(1e5, f64::NAN, n).unwrap_err(),
        "finite target enthalpy required"
    );
    assert_eq!(
        ph(1e5, 1e9, n).unwrap_err(),
        "energy/volume has no resolved state inside the supported package range"
    );
}

#[test]
fn design_requires_the_specified_branch_even_when_the_other_is_stable() {
    let t = MIN_TEMPERATURE_K;
    let p = MAX_PRESSURE_PA;
    assert!(design_phase(t, p, 0.5, false).is_ok());
    assert!(design_phase_stable(t, p, 0.5, false).unwrap());
    let unavailable = "specified liquid/vapor PR branch is unavailable";
    assert_eq!(design_phase(t, p, 0.5, true).unwrap_err(), unavailable);
    assert_eq!(
        design_phase_stable(t, p, 0.5, true).unwrap_err(),
        unavailable
    );
    for x in [-0.01, 1.01, f64::NAN] {
        assert_eq!(
            design_phase(t, p, x, false).unwrap_err(),
            "invalid design phase composition"
        );
    }
}

#[test]
fn pure_saturation_switches_stable_roots_and_preserves_lever_rule_endpoints() {
    let t = 330.0;
    for (i, n) in [[1.0, 0.0], [0.0, 1.0]].into_iter().enumerate() {
        let p = saturation_pressure(t, i).unwrap().unwrap();
        assert_eq!(tp(t, p * 0.999, n).unwrap().vapor_fraction(), 1.0);
        assert_eq!(tp(t, p * 1.001, n).unwrap().vapor_fraction(), 0.0);
        let at_pressure = saturation_temperature(p, i).unwrap().unwrap();
        close(at_pressure, t, 1e-12);
        for vapor in [false, true] {
            let v = design_phase(t, p, n[0], vapor).unwrap().volume_m3_mol;
            let h = design_phase(at_pressure, p, n[0], vapor)
                .unwrap()
                .enthalpy_j_mol;
            for state in [tv(t, v, n).unwrap(), ph(p, h, n).unwrap()] {
                assert_eq!(state.vapor.is_some(), vapor);
                assert_eq!(state.liquid.is_some(), !vapor);
                close(state.pressure_pa, p, 1e-12);
                close(state.temperature_k, t, 1e-12);
            }
        }
    }
}

#[test]
fn pure_single_phase_inversions_work_without_an_in_range_saturation_point() {
    let n = [1.0, 0.0];
    assert_eq!(saturation_pressure(MAX_TEMPERATURE_K, 0).unwrap(), None);
    let gas = tp(MAX_TEMPERATURE_K, 1e5, n).unwrap();
    let by_volume = tv(MAX_TEMPERATURE_K, gas.volume_m3, n).unwrap();
    close(by_volume.pressure_pa, gas.pressure_pa, 1e-10);
    assert_eq!(saturation_temperature(MIN_PRESSURE_PA, 0).unwrap(), None);
    let dilute = tp(350.0, MIN_PRESSURE_PA, n).unwrap();
    let by_enthalpy = ph(MIN_PRESSURE_PA, dilute.enthalpy_j, n).unwrap();
    close(by_enthalpy.temperature_k, dilute.temperature_k, 1e-8);
}

#[test]
fn binary_inversions_recover_both_sides_of_a_tie_line() {
    let (t, p) = (320.0, 277_509.9900520067);
    let reference = tp(t, p, [0.5, 0.5]).unwrap();
    let liquid = reference.liquid.unwrap();
    let vapor = reference.vapor.unwrap();
    let x = normalize(liquid.amounts).unwrap().0;
    let y = normalize(vapor.amounts).unwrap().0;
    for beta in [0.15, 0.85] {
        let mix = |l: f64, v: f64| (1.0 - beta) * l + beta * v;
        let n = std::array::from_fn(|i| mix(x[i], y[i]));
        let volume = mix(liquid.molar_volume_m3, vapor.molar_volume_m3);
        let h = mix(liquid.molar_enthalpy_j, vapor.molar_enthalpy_j);
        let u = h - p * volume;
        for state in [
            tv(t, volume, n).unwrap(),
            ph(p, h, n).unwrap(),
            uv(u, volume, n).unwrap(),
        ] {
            close(state.temperature_k, t, 1e-7);
            close(state.pressure_pa, p, 1e-7);
            close(state.vapor_fraction(), beta, 1e-7);
            close(state.internal_energy_j, u, 1e-7);
            let l = state.liquid.unwrap();
            let v = state.vapor.unwrap();
            for i in 0..2 {
                close(l.amounts[i], (1.0 - beta) * x[i], 1e-7);
                close(v.amounts[i], beta * y[i], 1e-7);
            }
        }
    }
}
