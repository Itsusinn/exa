//! Rigid-vessel equilibrium and temperature inversion at fixed volume or pressure.

use super::data::{check_pressure, check_temperature, normalize, pure_component};
use super::pr78::{evaluations, homogeneous_energy_pressure, pure_pressure};
use super::saturation::{pure_coexistence, saturation_pressure, saturation_temperature};
use super::{
    tp, ThermoState, MAX_PRESSURE_PA, MAX_TEMPERATURE_K, MIN_PRESSURE_PA, MIN_TEMPERATURE_K,
};

/// Equilibrium in a rigid vessel at a specified temperature. Includes pure
/// coexistence (volume lever rule), which a pressure-only root cannot express.
pub fn tv(t: f64, volume: f64, amounts: [f64; 2]) -> Result<ThermoState, String> {
    check_temperature(t)?;
    let (z, total) = normalize(amounts)?;
    if !volume.is_finite() || volume <= 0.0 {
        return Err("positive finite vessel volume required".into());
    }
    if let Some(i) = pure_component(z) {
        let v = volume / total;
        if let Some(p) = saturation_pressure(t, i)? {
            let roots = evaluations(t, p, z)?;
            if roots.len() == 2 && v >= roots[0].volume && v <= roots[1].volume {
                return pure_coexistence(
                    t,
                    p,
                    amounts,
                    (v - roots[0].volume) / (roots[1].volume - roots[0].volume),
                );
            }
        }
        let p = pure_pressure(t, v, i)?;
        check_pressure(p)?;
        let answer = tp(t, p, amounts)?;
        if (answer.volume_m3 / volume - 1.0).abs() > 1e-7 {
            return Err("requested pure TV state is unstable".into());
        }
        return Ok(answer);
    }
    let (mut lo, mut hi) = (MIN_PRESSURE_PA.ln(), MAX_PRESSURE_PA.ln());
    let low = tp(t, MIN_PRESSURE_PA, amounts)?;
    let high = tp(t, MAX_PRESSURE_PA, amounts)?;
    if volume > low.volume_m3 * (1.0 + 1e-9) || volume < high.volume_m3 * (1.0 - 1e-9) {
        return Err("requested TV state needs pressure outside package range".into());
    }
    let (mut low_volume, mut high_volume) = (low.volume_m3.ln(), high.volume_m3.ln());
    let target_volume = volume.ln();
    for _ in 0..44 {
        let fraction = ((low_volume - target_volume) / (low_volume - high_volume)).clamp(0.1, 0.9);
        let mid = lo + fraction * (hi - lo);
        let candidate = tp(t, mid.exp(), amounts)?;
        if (candidate.volume_m3 / volume - 1.0).abs() < 2e-9 {
            return Ok(candidate);
        }
        if candidate.volume_m3 > volume {
            lo = mid;
            low_volume = candidate.volume_m3.ln();
        } else {
            hi = mid;
            high_volume = candidate.volume_m3.ln();
        }
    }
    Err("PR78 TV pressure inversion did not converge".into())
}

fn inverse_temperature(
    target: f64,
    total: f64,
    evaluate: impl Fn(f64) -> Result<ThermoState, String>,
    value: impl Fn(&ThermoState) -> f64,
) -> Result<ThermoState, String> {
    if !target.is_finite() {
        return Err("finite target energy required".into());
    }
    let tolerance = 2e-9 * target.abs().max(total * 1000.0);
    let mut previous: Option<(f64, f64)> = None;
    // Capability errors at the endpoints need not preclude an interior state,
    // e.g. a dense liquid reaches the pressure ceiling before the T ceiling.
    for segment in 0..=20 {
        let t =
            MIN_TEMPERATURE_K + (MAX_TEMPERATURE_K - MIN_TEMPERATURE_K) * f64::from(segment) / 20.0;
        let Ok(candidate) = evaluate(t) else {
            previous = None;
            continue;
        };
        let error = value(&candidate) - target;
        if error.abs() <= tolerance {
            return Ok(candidate);
        }
        if let Some((previous_t, previous_error)) = previous.filter(|(_, e)| e * error < 0.0) {
            let (mut lo, mut hi) = (previous_t, t);
            let mut low_error = previous_error;
            for _ in 0..40 {
                let mid = (lo + hi) * 0.5;
                let result = evaluate(mid)?;
                let e = value(&result) - target;
                if e.abs() <= tolerance {
                    return Ok(result);
                }
                if e * low_error > 0.0 {
                    lo = mid;
                    low_error = e;
                } else {
                    hi = mid;
                }
            }
            return Err("thermodynamic energy inversion did not converge".into());
        }
        previous = Some((t, error));
    }
    Err("energy/volume has no resolved state inside the supported package range".into())
}

/// Recover equilibrium from total internal energy (J) and vessel volume (m³).
pub fn uv(energy: f64, volume: f64, amounts: [f64; 2]) -> Result<ThermoState, String> {
    let (z, total) = normalize(amounts)?;
    if !energy.is_finite() || !volume.is_finite() || volume <= 0.0 {
        return Err("finite energy and positive finite volume required".into());
    }
    // At fixed volume a homogeneous PR state has an explicit caloric equation.
    // This also resolves dense liquid states whose admitted pressure interval is
    // narrower than a temperature search grid. It is accepted ONLY after the TP
    // flash confirms phase stability and the original U/V specifications.
    if let Ok(result) = uv_homogeneous(energy, volume, amounts, z, total) {
        return Ok(result);
    }
    // A coupled Newton finish avoids dozens of nested pressure flashes in the
    // ordinary binary case. It only accepts converged, stable TP answers. Pure
    // coexistence is rank-deficient in TP and deliberately uses TV lever rules.
    if pure_component(z).is_none() {
        if let Ok(result) = uv_newton(energy, volume, amounts, total) {
            return Ok(result);
        }
    }
    inverse_temperature(
        energy,
        total,
        |t| tv(t, volume, amounts),
        |s| s.internal_energy_j,
    )
}

fn uv_homogeneous(
    energy: f64,
    volume: f64,
    amounts: [f64; 2],
    z: [f64; 2],
    total: f64,
) -> Result<ThermoState, String> {
    let v = volume / total;
    let evaluate = |t: f64| -> Result<(f64, f64), String> {
        let (u, p) = homogeneous_energy_pressure(t, v, z)?;
        Ok((u * total, p))
    };
    let (mut lo, mut hi) = (MIN_TEMPERATURE_K, MAX_TEMPERATURE_K);
    if energy < evaluate(lo)?.0 || energy > evaluate(hi)?.0 {
        return Err("homogeneous energy outside temperature bracket".into());
    }
    for _ in 0..44 {
        let t = (lo + hi) * 0.5;
        let (u, p) = evaluate(t)?;
        if (u - energy).abs() <= 1e-10 * energy.abs().max(total * 1000.0) {
            // Inverting an exactly-on-boundary state may miss by a few ulps.
            // Only roundoff-sized pressure excursions are clipped; the final
            // independent volume/energy checks still have to pass.
            let p =
                if (MIN_PRESSURE_PA * (1.0 - 1e-9)..=MAX_PRESSURE_PA * (1.0 + 1e-9)).contains(&p) {
                    p.clamp(MIN_PRESSURE_PA, MAX_PRESSURE_PA)
                } else {
                    p
                };
            let result = tp(t, p, amounts)?;
            if (result.volume_m3 / volume - 1.0).abs() < 2e-9
                && (result.internal_energy_j - energy).abs()
                    <= 2e-9 * energy.abs().max(total * 1000.0)
            {
                return Ok(result);
            }
            return Err("homogeneous UV root is not stable equilibrium".into());
        }
        if u < energy {
            lo = t;
        } else {
            hi = t;
        }
    }
    Err("homogeneous UV inversion did not converge".into())
}

fn uv_newton(
    energy: f64,
    volume: f64,
    amounts: [f64; 2],
    total: f64,
) -> Result<ThermoState, String> {
    let scale = total * 10_000.0;
    let residual = |s: &ThermoState| {
        [
            (s.internal_energy_j - energy) / scale,
            (s.volume_m3 / volume).ln(),
        ]
    };
    let norm = |f: [f64; 2]| f[0].abs().max(f[1].abs());
    let mut current = tv(330.0, volume, amounts)?;
    for _ in 0..16 {
        let f = residual(&current);
        if f[0].abs() < 2e-10 && f[1].abs() < 2e-9 {
            return Ok(current);
        }
        let dt = if current.temperature_k + 0.005 <= MAX_TEMPERATURE_K {
            0.005
        } else {
            -0.005
        };
        let dp: f64 = if current.pressure_pa * 1.00005 <= MAX_PRESSURE_PA {
            0.00005
        } else {
            -0.00005
        };
        let ft = residual(&tp(
            current.temperature_k + dt,
            current.pressure_pa,
            amounts,
        )?);
        let fp = residual(&tp(
            current.temperature_k,
            current.pressure_pa * dp.exp(),
            amounts,
        )?);
        let a = (ft[0] - f[0]) / dt;
        let c = (ft[1] - f[1]) / dt;
        let b = (fp[0] - f[0]) / dp;
        let d = (fp[1] - f[1]) / dp;
        let determinant = a * d - b * c;
        if !determinant.is_finite() || determinant.abs() < 1e-14 {
            return Err("UV Newton singular derivative".into());
        }
        let step_t = ((-f[0] * d + b * f[1]) / determinant).clamp(-30.0, 30.0);
        let step_p = ((c * f[0] - a * f[1]) / determinant).clamp(-2.0, 2.0);
        let mut accepted = None;
        for line in 0..10 {
            let fraction = 0.5_f64.powi(line);
            let t = current.temperature_k + fraction * step_t;
            let p = current.pressure_pa * (fraction * step_p).exp();
            if let Ok(candidate) = tp(t, p, amounts) {
                if norm(residual(&candidate)) < norm(f) {
                    accepted = Some(candidate);
                    break;
                }
            }
        }
        current = accepted.ok_or("UV Newton line search did not decrease residual")?;
    }
    Err("UV Newton iteration budget exhausted".into())
}

/// Recover equilibrium from pressure (Pa) and total enthalpy (J).
pub fn ph(p: f64, enthalpy: f64, amounts: [f64; 2]) -> Result<ThermoState, String> {
    check_pressure(p)?;
    let (z, total) = normalize(amounts)?;
    if !enthalpy.is_finite() {
        return Err("finite target enthalpy required".into());
    }
    if let Some(i) = pure_component(z) {
        if let Some(t) = saturation_temperature(p, i)? {
            let roots = evaluations(t, p, z)?;
            if roots.len() == 2 {
                let beta = (enthalpy / total - roots[0].enthalpy)
                    / (roots[1].enthalpy - roots[0].enthalpy);
                if (0.0..=1.0).contains(&beta) {
                    return pure_coexistence(t, p, amounts, beta);
                }
            }
        }
    }
    inverse_temperature(enthalpy, total, |t| tp(t, p, amounts), |s| s.enthalpy_j)
}
