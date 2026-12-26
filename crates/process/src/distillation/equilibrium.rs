//! Binary phi-phi bubble points at fixed pressure and liquid composition.
use super::{logistic, logit, norm, Budget};
use crate::thermo;

const MIN_X: f64 = 1e-12;

#[derive(Clone, Copy, Debug)]
pub(super) struct Bubble {
    pub(super) t: f64,
    pub(super) y: f64,
    pub(super) hl: f64,
    pub(super) hv: f64,
}

fn phase_residual(t: f64, p: f64, x: f64, y: f64) -> Result<([f64; 2], Bubble), String> {
    let liquid = thermo::design_phase(t, p, x, false)?;
    let vapor = thermo::design_phase(t, p, y, true)?;
    if vapor.volume_m3_mol <= liquid.volume_m3_mol * 1.01 {
        return Err("distinct equilibrium phases are unavailable".into());
    }
    let residual = [
        x.ln() + liquid.ln_phi[0] - y.ln() - vapor.ln_phi[0],
        (1.0 - x).ln() + liquid.ln_phi[1] - (1.0 - y).ln() - vapor.ln_phi[1],
    ];
    Ok((
        residual,
        Bubble {
            t,
            y,
            hl: liquid.enthalpy_j_mol,
            hv: vapor.enthalpy_j_mol,
        },
    ))
}

pub(super) fn bubble(p: f64, x: f64, budget: &Budget<'_>) -> Result<Bubble, String> {
    budget.check()?;
    if !(MIN_X..=1.0 - MIN_X).contains(&x) {
        return Err("column composition reached the trace-component numerical boundary".into());
    }
    let mut low = thermo::MIN_TEMPERATURE_K;
    let mut high = thermo::MAX_TEMPERATURE_K;
    for _ in 0..32 {
        let t = 0.5 * (low + high);
        let k = thermo::design_wilson_k(t, p)?;
        if x * k[0] + (1.0 - x) * k[1] > 1.0 {
            high = t;
        } else {
            low = t;
        }
    }
    let mut t = 0.5 * (low + high);
    let k = thermo::design_wilson_k(t, p)?;
    let mut ly = logit((x * k[0] / (x * k[0] + (1.0 - x) * k[1])).clamp(MIN_X, 1.0 - MIN_X));
    for _ in 0..40 {
        budget.check()?;
        let (r, state) = phase_residual(t, p, x, logistic(ly))?;
        if norm(&r) < 2e-11 {
            return Ok(state);
        }
        let dt = if t + 1e-3 <= thermo::MAX_TEMPERATURE_K {
            1e-3
        } else {
            -1e-3
        };
        let rt = phase_residual(t + dt, p, x, logistic(ly))?.0;
        let ry = phase_residual(t, p, x, logistic(ly + 1e-4))?.0;
        let a = (rt[0] - r[0]) / dt;
        let b = (ry[0] - r[0]) / 1e-4;
        let c = (rt[1] - r[1]) / dt;
        let d = (ry[1] - r[1]) / 1e-4;
        let determinant = a * d - b * c;
        if !determinant.is_finite() || determinant.abs() < 1e-12 {
            break;
        }
        let step_t = (-r[0] * d + b * r[1]) / determinant;
        let step_y = (-a * r[1] + r[0] * c) / determinant;
        let mut alpha = 1.0f64.min(8.0 / step_t.abs()).min(2.0 / step_y.abs());
        let mut accepted = false;
        for _ in 0..16 {
            let next_t = t + alpha * step_t;
            let next_ly = ly + alpha * step_y;
            if let Ok((rr, _)) = phase_residual(next_t, p, x, logistic(next_ly)) {
                if norm(&rr) < norm(&r) {
                    t = next_t;
                    ly = next_ly;
                    accepted = true;
                    break;
                }
            }
            alpha *= 0.5;
        }
        if !accepted {
            break;
        }
    }
    Err("equilibrium bubble point is outside the supported domain or did not converge".into())
}
