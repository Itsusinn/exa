//! Reduced MESH equations per mole of feed and conversion to physical streams.
use super::equilibrium::{bubble, Bubble};
use super::{logistic, logit, Budget};
use exa_model::{DistillationResult, DistillationSpec, DistillationStage};

const ENERGY_SCALE: f64 = 30_000.0;

pub(super) struct Column {
    x: Vec<f64>,
    v: Vec<f64>,
    l: Vec<f64>,
    phases: Vec<Bubble>,
    condenser: Bubble,
    pub(super) residual: Vec<f64>,
}

// The unknowns are liquid composition logits followed by log vapor flows.
// Reflux fixes the top vapor flow, leaving one fewer flow than compositions.
pub(super) fn seed(
    spec: &DistillationSpec,
    feed_h: f64,
    spread: f64,
    budget: &Budget<'_>,
) -> Result<Vec<f64>, String> {
    let count = usize::from(spec.trays) + 1;
    let z = spec.butane_fraction;
    let d = spec.distillate_fraction;
    let f = bubble(spec.pressure_pa, z, budget)?;
    let alpha = (f.y / (1.0 - f.y)) / (z / (1.0 - z));
    let xd = z + spread * (1.0 - z).min(z * (1.0 - d) / d);
    let xb = ((z - d * xd) / (1.0 - d)).clamp(1e-7, 1.0 - 1e-7);
    let top = xd / (alpha - (alpha - 1.0) * xd);
    let mut variables: Vec<_> = (0..count)
        .map(|j| logit(top) + j as f64 / (count - 1) as f64 * (logit(xb) - logit(top)))
        .collect();
    let q = ((f.hv - feed_h) / (f.hv - f.hl)).clamp(-2.0, 3.0);
    let upper_v = (1.0 + spec.reflux_ratio) * d;
    let lower_v = (upper_v + q - 1.0).max(0.02);
    for j in 1..count {
        variables.push(if j + 1 > usize::from(spec.feed_tray) {
            lower_v.ln()
        } else {
            upper_v.ln()
        });
    }
    Ok(variables)
}

pub(super) fn evaluate(
    spec: &DistillationSpec,
    variables: &[f64],
    feed_h: f64,
    budget: &Budget<'_>,
) -> Result<Column, String> {
    let count = usize::from(spec.trays) + 1;
    let d = spec.distillate_fraction;
    let reflux = spec.reflux_ratio * d;
    let x: Vec<_> = variables[..count].iter().map(|u| logistic(*u)).collect();
    let phases = x
        .iter()
        .map(|x| bubble(spec.pressure_pa, *x, budget))
        .collect::<Result<Vec<_>, _>>()?;
    let condenser = bubble(spec.pressure_pa, phases[0].y, budget)?;
    let mut v = vec![(1.0 + spec.reflux_ratio) * d];
    v.extend(variables[count..].iter().map(|u| u.exp()));
    let l: Vec<f64> = (0..count)
        .map(|j| {
            if j + 1 == count {
                1.0 - d
            } else {
                v[j + 1]
                    + if j + 1 >= usize::from(spec.feed_tray) {
                        1.0
                    } else {
                        0.0
                    }
                    - d
            }
        })
        .collect();
    if l.iter()
        .chain(&v)
        .any(|q| !q.is_finite() || *q <= 1e-9 || *q > 100.0)
    {
        return Err("dry tray or internal flow outside bounded design domain".into());
    }
    let mut residual = Vec::with_capacity(2 * count - 1);
    for j in 0..count {
        let (incoming_l, lx, lh) = if j == 0 {
            (reflux, phases[0].y, condenser.hl)
        } else {
            (l[j - 1], x[j - 1], phases[j - 1].hl)
        };
        let (incoming_v, vy, vh) = if j + 1 == count {
            (0.0, 0.0, 0.0)
        } else {
            (v[j + 1], phases[j + 1].y, phases[j + 1].hv)
        };
        let feed = if j + 1 == usize::from(spec.feed_tray) {
            1.0
        } else {
            0.0
        };
        residual.push(
            incoming_l * lx + incoming_v * vy + feed * spec.butane_fraction
                - l[j] * x[j]
                - v[j] * phases[j].y,
        );
        if j + 1 < count {
            residual.push(
                (incoming_l * lh + incoming_v * vh + feed * feed_h
                    - l[j] * phases[j].hl
                    - v[j] * phases[j].hv)
                    / ENERGY_SCALE,
            );
        }
    }
    Ok(Column {
        x,
        v,
        l,
        phases,
        condenser,
        residual,
    })
}

pub(super) fn result(
    spec: &DistillationSpec,
    state: &Column,
    iterations: u32,
) -> DistillationResult {
    let last = state.x.len() - 1;
    let f = spec.feed_mol_s;
    let d = spec.distillate_fraction;
    DistillationResult {
        spec: spec.clone(),
        stages: state
            .phases
            .iter()
            .enumerate()
            .map(|(j, phase)| DistillationStage {
                number: j as u8 + 1,
                temperature_k: phase.t,
                liquid_butane_fraction: state.x[j],
                vapor_butane_fraction: phase.y,
                liquid_mol_s: f * state.l[j],
                vapor_mol_s: f * state.v[j],
            })
            .collect(),
        distillate_mol_s: f * d,
        bottoms_mol_s: f * (1.0 - d),
        distillate_butane_fraction: state.phases[0].y,
        bottoms_butane_fraction: state.x[last],
        condenser_temperature_k: state.condenser.t,
        condenser_duty_w: f * state.v[0] * (state.phases[0].hv - state.condenser.hl),
        reboiler_duty_w: f
            * (state.l[last] * state.phases[last].hl + state.v[last] * state.phases[last].hv
                - state.l[last - 1] * state.phases[last - 1].hl),
        max_component_residual_mol_s: 0.0,
        max_energy_residual_w: 0.0,
        max_equilibrium_residual: 0.0,
        iterations,
    }
}
