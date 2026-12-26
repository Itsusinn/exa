//! Fixed-pressure binary equilibrium-stage design calculator.
//!
//! All tray compositions, flows and enthalpies solve the steady MESH equations.
//! Total flow balances are eliminated algebraically; phi-phi bubble points
//! eliminate temperature and vapour composition. Constant molar overflow is
//! only a seed, never the published model. The column has no world inventory.
use crate::thermo;
use exa_model::{DistillationResult, DistillationSpec};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

mod column;
mod equilibrium;
mod iteration;
mod validation;

#[cfg(test)]
mod tests;

use validation::audit_with_budget;

const MAX_SECONDS: u64 = 8;

struct Budget<'a> {
    cancel: &'a AtomicBool,
    started: Instant,
}

impl<'a> Budget<'a> {
    fn new(cancel: &'a AtomicBool) -> Self {
        Self {
            cancel,
            started: Instant::now(),
        }
    }

    fn check(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        if self.started.elapsed() > Duration::from_secs(MAX_SECONDS) {
            return Err("distillation calculation exceeded its bounded time budget".into());
        }
        Ok(())
    }
}

fn logistic(a: f64) -> f64 {
    1.0 / (1.0 + (-a).exp())
}

fn logit(x: f64) -> f64 {
    (x / (1.0 - x)).ln()
}

fn norm(a: &[f64]) -> f64 {
    a.iter().fold(0.0f64, |m, v| m.max(v.abs()))
}

/// Returns only a rigorously audited solution. Cancellation is cooperative and
/// checked in every bubble-point and Newton iteration; no global state is kept.
pub fn solve(spec: &DistillationSpec, cancel: &AtomicBool) -> Result<DistillationResult, String> {
    let budget = Budget::new(cancel);
    budget.check()?;
    if !spec.valid() {
        return Err("invalid distillation input".into());
    }
    let feed_h = thermo::tp(
        spec.feed_temperature_k,
        spec.pressure_pa,
        [spec.butane_fraction, 1.0 - spec.butane_fraction],
    )?
    .enthalpy_j;
    let mut result = iteration::solve_column(spec, feed_h, &budget)?;
    audit_with_budget(&mut result, &budget)?;
    Ok(result)
}

/// Independently recheck both components, every stage and the column boundary
/// using fresh EOS phase evaluations and a fresh feed flash. On failure the
/// original report is unchanged.
pub fn audit(result: &mut DistillationResult, cancel: &AtomicBool) -> Result<(), String> {
    audit_with_budget(result, &Budget::new(cancel))
}
