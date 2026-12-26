//! Binary phase stability and temperature/pressure flash.

use super::data::{check_pressure, check_temperature, initial_ln_k, normalize, pure_component};
use super::pr78::{evaluations, lowest_gibbs, Evaluation};
use super::{phase, state, ThermoState};

fn single(t: f64, p: f64, amounts: [f64; 2], e: Evaluation) -> Result<ThermoState, String> {
    if e.liquid_like {
        state(t, p, Some(phase(e, amounts, p)), None)
    } else {
        state(t, p, None, Some(phase(e, amounts, p)))
    }
}

// Binary tangent-plane distance. A deterministic coarse grid plus bounded local
// minimizations checks both roots, including trace-rich endpoints. A negative
// minimum proves instability; unresolved flash/product stability is an error.
pub(super) fn stability(t: f64, p: f64, z: [f64; 2], feed: Evaluation) -> Result<f64, String> {
    let chemical = [z[0].ln() + feed.ln_phi[0], z[1].ln() + feed.ln_phi[1]];
    let objective = |x0: f64| -> Result<f64, String> {
        let x = [x0, 1.0 - x0];
        let e = lowest_gibbs(t, p, x)?;
        Ok((0..2)
            .filter(|i| x[*i] > 0.0)
            .map(|i| x[i] * (x[i].ln() + e.ln_phi[i] - chemical[i]))
            .sum())
    };
    let mut grid = vec![0.0, 1e-10, 1e-6, z[0], 1.0 - 1e-6, 1.0 - 1e-10, 1.0];
    grid.extend((1..16).map(|i| f64::from(i) / 16.0));
    grid.sort_by(f64::total_cmp);
    grid.dedup_by(|a, b| *a == *b);
    let values: Vec<f64> = grid
        .iter()
        .map(|x| objective(*x))
        .collect::<Result<_, _>>()?;
    let mut minimum = values.iter().copied().fold(0.0, f64::min);
    for i in 1..grid.len() - 1 {
        if values[i] > values[i - 1] || values[i] > values[i + 1] {
            continue;
        }
        let (mut lo, mut hi) = (grid[i - 1], grid[i + 1]);
        for _ in 0..32 {
            let a = lo + (hi - lo) * 0.3819660112501051;
            let b = hi - (hi - lo) * 0.3819660112501051;
            let fa = objective(a)?;
            let fb = objective(b)?;
            minimum = minimum.min(fa).min(fb);
            if fa < fb {
                hi = b;
            } else {
                lo = a;
            }
        }
    }
    Ok(minimum)
}

fn vapor_fraction(z: [f64; 2], k: [f64; 2]) -> f64 {
    let rr = |beta: f64| {
        (0..2)
            .map(|i| z[i] * (k[i] - 1.0) / (1.0 + beta * (k[i] - 1.0)))
            .sum::<f64>()
    };
    if rr(0.0) <= 0.0 {
        return 0.0;
    }
    if rr(1.0) >= 0.0 {
        return 1.0;
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..48 {
        let mid = (lo + hi) * 0.5;
        if rr(mid) > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) * 0.5
}

/// Temperature/pressure flash. At exact pure saturation TP cannot specify the
/// phase amount; the lower-Gibbs root is returned. Use PH/TV/UV for coexistence.
pub fn tp(t: f64, p: f64, amounts: [f64; 2]) -> Result<ThermoState, String> {
    check_temperature(t)?;
    check_pressure(p)?;
    let (z, total) = normalize(amounts)?;
    let feed = lowest_gibbs(t, p, z)?;
    if pure_component(z).is_some() || stability(t, p, z, feed)? >= -1e-8 {
        return single(t, p, amounts, feed);
    }
    let mut ln_k = initial_ln_k(t, p)?;
    for _ in 0..160 {
        let k = ln_k.map(|v| v.clamp(-40.0, 40.0).exp());
        let beta = vapor_fraction(z, k);
        let x_raw = std::array::from_fn(|i| z[i] / (1.0 + beta * (k[i] - 1.0)));
        let (x, _) = normalize(x_raw)?;
        let (y, _) = normalize(std::array::from_fn(|i| x[i] * k[i]))?;
        let liquid = evaluations(t, p, x)?[0];
        let vapor = *evaluations(t, p, y)?.last().ok_or("missing vapor root")?;
        let next = std::array::from_fn::<_, 2, _>(|i| liquid.ln_phi[i] - vapor.ln_phi[i]);
        let error = (0..2)
            .map(|i| (next[i] - ln_k[i]).abs())
            .fold(0.0, f64::max);
        if error < 1e-10 {
            if beta <= 0.0 || beta >= 1.0 || (x[0] - y[0]).abs() < 1e-8 {
                return Err("PR78 flash collapsed to unstable feed".into());
            }
            if stability(t, p, x, liquid)? < -2e-7 || stability(t, p, y, vapor)? < -2e-7 {
                return Err("PR78 flash products failed tangent-plane stability".into());
            }
            let gas = std::array::from_fn(|i| total * beta * y[i]);
            // The subtraction preserves each component exactly, not just total moles.
            let condensed = std::array::from_fn(|i| amounts[i] - gas[i]);
            if condensed.iter().any(|n| *n < 0.0) {
                return Err("PR78 flash component balance failed".into());
            }
            return state(
                t,
                p,
                Some(phase(liquid, condensed, p)),
                Some(phase(vapor, gas, p)),
            );
        }
        for i in 0..2 {
            ln_k[i] += 0.8 * (next[i] - ln_k[i]);
        }
    }
    Err("PR78 TP flash did not converge within 160 iterations".into())
}
