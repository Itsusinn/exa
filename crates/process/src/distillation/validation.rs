//! Rebuild phase properties and close the physical balances from the report alone.
use super::{equilibrium::bubble, Budget};
use crate::thermo;
use exa_model::DistillationResult;

struct Properties {
    liquid: Vec<f64>,
    vapor: Vec<f64>,
    condenser_h: f64,
    feed_h: f64,
    equilibrium: f64,
}

struct Residuals {
    component: f64,
    energy: f64,
    equilibrium: f64,
}

pub(super) fn audit_with_budget(
    result: &mut DistillationResult,
    budget: &Budget<'_>,
) -> Result<(), String> {
    let residuals = recompute(result, budget)?;
    residuals.publish(result, budget)
}

fn check_phases(result: &DistillationResult, budget: &Budget<'_>) -> Result<Properties, String> {
    let spec = &result.spec;
    let condenser = thermo::design_phase(
        result.condenser_temperature_k,
        spec.pressure_pa,
        result.distillate_butane_fraction,
        false,
    )?;
    let mut liquid = vec![];
    let mut vapor = vec![];
    let mut equilibrium = 0.0f64;
    for (j, stage) in result.stages.iter().enumerate() {
        budget.check()?;
        if stage.number != j as u8 + 1
            || !stage.liquid_mol_s.is_finite()
            || !stage.vapor_mol_s.is_finite()
            || stage.liquid_mol_s <= 0.0
            || stage.vapor_mol_s <= 0.0
        {
            return Err("invalid reported stage flows".into());
        }
        let l = thermo::design_phase(
            stage.temperature_k,
            spec.pressure_pa,
            stage.liquid_butane_fraction,
            false,
        )?;
        let v = thermo::design_phase(
            stage.temperature_k,
            spec.pressure_pa,
            stage.vapor_butane_fraction,
            true,
        )?;
        if v.volume_m3_mol <= l.volume_m3_mol * 1.01 {
            return Err("degenerate reported equilibrium phases".into());
        }
        for k in 0..2 {
            let x = if k == 0 {
                stage.liquid_butane_fraction
            } else {
                1.0 - stage.liquid_butane_fraction
            };
            let y = if k == 0 {
                stage.vapor_butane_fraction
            } else {
                1.0 - stage.vapor_butane_fraction
            };
            equilibrium = equilibrium.max((x.ln() + l.ln_phi[k] - y.ln() - v.ln_phi[k]).abs());
        }
        if !thermo::design_phase_stable(
            stage.temperature_k,
            spec.pressure_pa,
            stage.liquid_butane_fraction,
            false,
        )? || !thermo::design_phase_stable(
            stage.temperature_k,
            spec.pressure_pa,
            stage.vapor_butane_fraction,
            true,
        )? {
            return Err("unstable reported tray phase".into());
        }
        liquid.push(l.enthalpy_j_mol);
        vapor.push(v.enthalpy_j_mol);
    }
    // A total condenser delivers saturated liquid at the distillate composition.
    let saturation = bubble(spec.pressure_pa, result.distillate_butane_fraction, budget)?;
    if (saturation.t - result.condenser_temperature_k).abs() > 1e-6 {
        return Err("condenser saturation audit failed".into());
    }
    if !thermo::design_phase_stable(
        result.condenser_temperature_k,
        spec.pressure_pa,
        result.distillate_butane_fraction,
        false,
    )? {
        return Err("unstable condenser liquid".into());
    }
    let feed = thermo::tp(
        spec.feed_temperature_k,
        spec.pressure_pa,
        [spec.butane_fraction, 1.0 - spec.butane_fraction],
    )?;
    Ok(Properties {
        liquid,
        vapor,
        condenser_h: condenser.enthalpy_j_mol,
        feed_h: feed.enthalpy_j,
        equilibrium,
    })
}

fn recompute(result: &DistillationResult, budget: &Budget<'_>) -> Result<Residuals, String> {
    budget.check()?;
    if !result.valid() {
        return Err("invalid column audit input".into());
    }
    let spec = &result.spec;
    let f = spec.feed_mol_s;
    let d = result.distillate_mol_s;
    let b = result.bottoms_mol_s;
    let reflux = spec.reflux_ratio * d;
    let stages = &result.stages;
    let last = stages.len() - 1;
    let Properties {
        liquid,
        vapor,
        condenser_h,
        feed_h,
        equilibrium,
    } = check_phases(result, budget)?;
    let mut component = 0.0f64;
    let mut energy = 0.0f64;
    for (j, stage) in stages.iter().enumerate() {
        let (il, ix, ih) = if j == 0 {
            (reflux, result.distillate_butane_fraction, condenser_h)
        } else {
            (
                stages[j - 1].liquid_mol_s,
                stages[j - 1].liquid_butane_fraction,
                liquid[j - 1],
            )
        };
        let (iv, iy, vh) = if j == last {
            (0.0, 0.0, 0.0)
        } else {
            (
                stages[j + 1].vapor_mol_s,
                stages[j + 1].vapor_butane_fraction,
                vapor[j + 1],
            )
        };
        let input = if j + 1 == usize::from(spec.feed_tray) {
            f
        } else {
            0.0
        };
        for k in 0..2 {
            let part = |x: f64| if k == 0 { x } else { 1.0 - x };
            component = component.max(
                (il * part(ix) + iv * part(iy) + input * part(spec.butane_fraction)
                    - stage.liquid_mol_s * part(stage.liquid_butane_fraction)
                    - stage.vapor_mol_s * part(stage.vapor_butane_fraction))
                .abs(),
            );
        }
        energy = energy.max(
            (il * ih
                + iv * vh
                + input * feed_h
                + if j == last {
                    result.reboiler_duty_w
                } else {
                    0.0
                }
                - stage.liquid_mol_s * liquid[j]
                - stage.vapor_mol_s * vapor[j])
                .abs(),
        );
    }
    for k in 0..2 {
        let part = |x: f64| if k == 0 { x } else { 1.0 - x };
        component = component.max(
            (f * part(spec.butane_fraction)
                - d * part(result.distillate_butane_fraction)
                - b * part(result.bottoms_butane_fraction))
            .abs(),
        );
        component = component.max(
            (stages[0].vapor_mol_s * part(stages[0].vapor_butane_fraction)
                - (d + reflux) * part(result.distillate_butane_fraction))
            .abs(),
        );
        component = component.max(
            (stages[last].liquid_mol_s * part(stages[last].liquid_butane_fraction)
                - b * part(result.bottoms_butane_fraction))
            .abs(),
        );
    }
    component = component
        .max((d - f * spec.distillate_fraction).abs())
        .max((d + b - f).abs());
    energy = energy.max(
        (stages[0].vapor_mol_s * vapor[0] - (d + reflux) * condenser_h - result.condenser_duty_w)
            .abs(),
    );
    energy = energy.max(
        (f * feed_h + result.reboiler_duty_w
            - result.condenser_duty_w
            - d * condenser_h
            - b * liquid[last])
            .abs(),
    );
    if !component.is_finite()
        || !energy.is_finite()
        || !equilibrium.is_finite()
        || component > f * 2e-8
        || energy > f * 2e-4
        || equilibrium > 2e-8
        || result.condenser_duty_w < 0.0
        || result.reboiler_duty_w < 0.0
        || !result.condenser_duty_w.is_finite()
        || !result.reboiler_duty_w.is_finite()
    {
        return Err(format!("independent MESH audit failed: component={component:e}, energy={energy:e}, equilibrium={equilibrium:e}"));
    }
    Ok(Residuals {
        component,
        energy,
        equilibrium,
    })
}

impl Residuals {
    fn publish(self, result: &mut DistillationResult, budget: &Budget<'_>) -> Result<(), String> {
        budget.check()?;
        result.max_component_residual_mol_s = self.component;
        result.max_energy_residual_w = self.energy;
        result.max_equilibrium_residual = self.equilibrium;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::distillation::{solve, MAX_SECONDS};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    #[test]
    fn cancellation_or_timeout_after_balance_checks_preserves_the_report() {
        let mut report = solve(&Default::default(), &AtomicBool::new(false)).unwrap();
        report.max_component_residual_mol_s = 1.0;
        report.max_energy_residual_w = 2.0;
        report.max_equilibrium_residual = 3.0;
        let original = report.clone();

        for cancelled in [false, true] {
            let cancel = AtomicBool::new(false);
            let mut budget = Budget::new(&cancel);
            let residuals = recompute(&report, &budget).unwrap();
            let expected = if cancelled {
                cancel.store(true, Ordering::Relaxed);
                "cancelled"
            } else {
                budget.started -= Duration::from_secs(MAX_SECONDS + 1);
                "distillation calculation exceeded its bounded time budget"
            };
            assert_eq!(
                residuals.publish(&mut report, &budget).unwrap_err(),
                expected
            );
            assert_eq!(report, original);
        }
    }
}
