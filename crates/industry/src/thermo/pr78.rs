//! PR78 mixture parameters, physical roots and fixed-volume evaluations.

use super::data::{ideal_enthalpy, pure_parameters, R};

const KIJ: f64 = 0.0174;
const SQRT_2: f64 = std::f64::consts::SQRT_2;
const ROOT_SEPARATION: f64 = 1e-10;

#[derive(Clone, Copy, Debug)]
pub(super) struct Evaluation {
    pub(super) volume: f64,
    pub(super) enthalpy: f64,
    pub(super) ln_phi: [f64; 2],
    // For a single subcritical root, the critical covolume separates its branch.
    pub(super) liquid_like: bool,
}

// Independent implementation of the PR cubic; Newton polishing is kept within
// adjacent stationary points to avoid moving a liquid root to the vapour branch.
fn cubic_roots(a: f64, b: f64) -> Vec<f64> {
    let c2 = b - 1.0;
    let c1 = a - 3.0 * b * b - 2.0 * b;
    let c0 = -a * b + b * b + b * b * b;
    let q = c1 - c2 * c2 / 3.0;
    let r = 2.0 * c2.powi(3) / 27.0 - c2 * c1 / 3.0 + c0;
    let discriminant = r * r / 4.0 + q.powi(3) / 27.0;
    let mut roots = if discriminant >= 0.0 {
        let s = (-r / 2.0 + discriminant.sqrt().copysign(-r)).cbrt();
        let z = if s != 0.0 { s - q / (3.0 * s) } else { 0.0 };
        vec![z - c2 / 3.0]
    } else {
        let scale = 2.0 * (-q / 3.0).sqrt();
        let angle = ((3.0 * r / (2.0 * q)) * (-3.0 / q).sqrt())
            .clamp(-1.0, 1.0)
            .acos()
            / 3.0;
        (0..3)
            .map(|i| {
                scale * (angle - f64::from(i) * 2.0 * std::f64::consts::PI / 3.0).cos() - c2 / 3.0
            })
            .collect()
    };
    let extrema = (c2 * c2 - 3.0 * c1).max(0.0).sqrt();
    let turning = [(-c2 - extrema) / 3.0, (-c2 + extrema) / 3.0];
    for root in &mut roots {
        for _ in 0..3 {
            let derivative = (3.0 * *root + 2.0 * c2) * *root + c1;
            if derivative.abs() < 1e-12 {
                break;
            }
            let next = *root - (((*root + c2) * *root + c1) * *root + c0) / derivative;
            if turning.iter().any(|s| (*root - s) * (next - s) < 0.0) {
                break;
            }
            *root = next;
        }
    }
    roots.retain(|z| z.is_finite() && *z > b);
    roots.sort_by(f64::total_cmp);
    roots.dedup_by(|a, b| (*a - *b).abs() < ROOT_SEPARATION);
    roots
}

struct MixtureParameters {
    a: f64,
    da: f64,
    b: f64,
    pure_b: [f64; 2],
    sum_a: [f64; 2],
    ideal_h: f64,
}

fn mixture_parameters(t: f64, x: [f64; 2]) -> Result<MixtureParameters, String> {
    let (a, da, b) = pure_parameters(t)?;
    let cross = (a[0] * a[1]).sqrt() * (1.0 - KIJ);
    let cross_dt = cross * 0.5 * (da[0] / a[0] + da[1] / a[1]);
    let am = x[0] * x[0] * a[0] + 2.0 * x[0] * x[1] * cross + x[1] * x[1] * a[1];
    let dam = x[0] * x[0] * da[0] + 2.0 * x[0] * x[1] * cross_dt + x[1] * x[1] * da[1];
    let bm = x[0] * b[0] + x[1] * b[1];
    let sum_a = [x[0] * a[0] + x[1] * cross, x[0] * cross + x[1] * a[1]];
    let ideal_h = ideal_enthalpy(t, x)?;
    Ok(MixtureParameters {
        a: am,
        da: dam,
        b: bm,
        pure_b: b,
        sum_a,
        ideal_h,
    })
}

fn pressure(t: f64, v: f64, a: f64, b: f64) -> f64 {
    R * t / (v - b) - a / (v * (v + b) + b * (v - b))
}

pub(super) fn pure_pressure(t: f64, v: f64, i: usize) -> Result<f64, String> {
    let (a, _, b) = pure_parameters(t)?;
    if v <= b[i] {
        return Err("vessel volume below PR78 covolume".into());
    }
    Ok(pressure(t, v, a[i], b[i]))
}

pub(super) fn homogeneous_energy_pressure(
    t: f64,
    v: f64,
    z: [f64; 2],
) -> Result<(f64, f64), String> {
    let m = mixture_parameters(t, z)?;
    if v <= m.b {
        return Err("volume below mixture covolume".into());
    }
    let p = pressure(t, v, m.a, m.b);
    let logarithm = ((v + (1.0 + SQRT_2) * m.b) / (v + (1.0 - SQRT_2) * m.b)).ln();
    let u = m.ideal_h - R * t + (t * m.da - m.a) / (2.0 * SQRT_2 * m.b) * logarithm;
    Ok((u, p))
}

pub(super) fn evaluations(t: f64, p: f64, x: [f64; 2]) -> Result<Vec<Evaluation>, String> {
    let MixtureParameters {
        a: am,
        da: dam,
        b: bm,
        pure_b: b,
        sum_a,
        ideal_h,
    } = mixture_parameters(t, x)?;
    let ar = am * p / (R * R * t * t);
    let br = bm * p / (R * t);
    let roots = cubic_roots(ar, br);
    if roots.is_empty() {
        return Err("PR78 has no physical root".into());
    }
    // The middle root is mechanically unstable and is never an admitted phase.
    let selected = [roots[0], *roots.last().ok_or("missing PR78 root")?];
    let mut result = Vec::with_capacity(2);
    for (branch, z) in selected.into_iter().enumerate() {
        if branch == 1 && (z - selected[0]).abs() < ROOT_SEPARATION {
            continue;
        }
        let logarithm = ((z + (1.0 + SQRT_2) * br) / (z + (1.0 - SQRT_2) * br)).ln();
        let ln_phi = std::array::from_fn(|i| {
            b[i] / bm * (z - 1.0)
                - (z - br).ln()
                - ar / (2.0 * SQRT_2 * br) * (2.0 * sum_a[i] / am - b[i] / bm) * logarithm
        });
        let enthalpy =
            ideal_h + R * t * (z - 1.0) + (t * dam - am) / (2.0 * SQRT_2 * bm) * logarithm;
        let volume = z * R * t / p;
        if !enthalpy.is_finite() || ln_phi.iter().any(|f| !f.is_finite()) || volume <= 0.0 {
            return Err("invalid PR78 phase".into());
        }
        result.push(Evaluation {
            volume,
            enthalpy,
            ln_phi,
            liquid_like: if roots.len() > 1 {
                branch == 0
            } else {
                volume < 3.95 * bm
            },
        });
    }
    Ok(result)
}

fn gibbs(e: Evaluation, x: [f64; 2]) -> f64 {
    x[0] * e.ln_phi[0] + x[1] * e.ln_phi[1]
}

pub(super) fn lowest_gibbs(t: f64, p: f64, x: [f64; 2]) -> Result<Evaluation, String> {
    Ok(evaluations(t, p, x)?
        .into_iter()
        .min_by(|a, b| gibbs(*a, x).total_cmp(&gibbs(*b, x)))
        .expect("evaluations always returns at least one root"))
}

pub(super) fn specified_branch(
    t: f64,
    p: f64,
    x: [f64; 2],
    vapor: bool,
) -> Result<Evaluation, String> {
    evaluations(t, p, x)?
        .into_iter()
        .find(|e| e.liquid_like != vapor)
        .ok_or_else(|| "specified liquid/vapor PR branch is unavailable".into())
}
