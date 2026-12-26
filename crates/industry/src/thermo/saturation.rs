//! Pure-component fugacity equality and coexistence at a prescribed vapor fraction.

use super::data::normalize;
use super::pr78::evaluations;
use super::{
    phase, state, ThermoState, MAX_PRESSURE_PA, MAX_TEMPERATURE_K, MIN_PRESSURE_PA,
    MIN_TEMPERATURE_K,
};

// Sign for a pure subcritical phase: liquid is stable above Ps, vapour below Ps.
fn saturation_sign(t: f64, p: f64, component: usize) -> Result<f64, String> {
    let mut x = [0.0; 2];
    x[component] = 1.0;
    let roots = evaluations(t, p, x)?;
    Ok(if roots.len() == 2 {
        roots[0].ln_phi[component] - roots[1].ln_phi[component]
    } else if roots[0].liquid_like {
        -1.0
    } else {
        1.0
    })
}

pub(super) fn saturation_pressure(t: f64, component: usize) -> Result<Option<f64>, String> {
    let (mut lo, mut hi) = (MIN_PRESSURE_PA.ln(), MAX_PRESSURE_PA.ln());
    if saturation_sign(t, MIN_PRESSURE_PA, component)? < 0.0
        || saturation_sign(t, MAX_PRESSURE_PA, component)? > 0.0
    {
        return Ok(None);
    }
    for _ in 0..48 {
        let mid = (lo + hi) * 0.5;
        if saturation_sign(t, mid.exp(), component)? > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok(Some(((lo + hi) * 0.5).exp()))
}

pub(super) fn saturation_temperature(p: f64, component: usize) -> Result<Option<f64>, String> {
    if saturation_sign(MIN_TEMPERATURE_K, p, component)? <= 0.0
        && saturation_sign(MAX_TEMPERATURE_K, p, component)? >= 0.0
    {
        let (mut lo, mut hi) = (MIN_TEMPERATURE_K, MAX_TEMPERATURE_K);
        for _ in 0..44 {
            let mid = (lo + hi) * 0.5;
            if saturation_sign(mid, p, component)? > 0.0 {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        Ok(Some((lo + hi) * 0.5))
    } else {
        Ok(None)
    }
}

pub(super) fn pure_coexistence(
    t: f64,
    p: f64,
    amounts: [f64; 2],
    beta: f64,
) -> Result<ThermoState, String> {
    let (x, _) = normalize(amounts)?;
    let roots = evaluations(t, p, x)?;
    if roots.len() != 2 || !(0.0..=1.0).contains(&beta) {
        return Err("pure coexistence requires distinct physical roots".into());
    }
    state(
        t,
        p,
        (beta < 1.0).then(|| phase(roots[0], amounts.map(|n| n * (1.0 - beta)), p)),
        (beta > 0.0).then(|| phase(roots[1], amounts.map(|n| n * beta), p)),
    )
}
