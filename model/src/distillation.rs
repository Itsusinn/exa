//! Bounded inputs and observations for an isolated binary column calculation.
//! These are transient design requests, never world inventories or saved equipment.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(not(verus_keep_ghost))]
use serde::{Deserialize, Serialize};

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub struct DistillationSpec {
    /// Equilibrium trays excluding the total condenser and equilibrium reboiler.
    pub trays: u8,
    pub feed_tray: u8,
    pub feed_mol_s: f64,
    pub butane_fraction: f64,
    pub feed_temperature_k: f64,
    pub pressure_pa: f64,
    pub reflux_ratio: f64,
    pub distillate_fraction: f64,
}
impl Default for DistillationSpec {
    fn default() -> Self {
        Self {
            trays: 6,
            feed_tray: 3,
            feed_mol_s: 1.0,
            butane_fraction: 0.5,
            feed_temperature_k: 330.0,
            pressure_pa: 400_000.0,
            reflux_ratio: 2.0,
            distillate_fraction: 0.5,
        }
    }
}
impl DistillationSpec {
    pub fn valid(&self) -> bool {
        (2..=12).contains(&self.trays)
            && (1..=self.trays).contains(&self.feed_tray)
            && bounded(self.feed_mol_s, 0.001, 1000.0)
            && bounded(self.butane_fraction, 0.01, 0.99)
            && bounded(self.feed_temperature_k, 293.15, 400.0)
            && bounded(self.pressure_pa, 100_000.0, 2_000_000.0)
            && bounded(self.reflux_ratio, 0.05, 20.0)
            && bounded(self.distillate_fraction, 0.01, 0.99)
    }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub struct DistillationStage {
    /// 1..=trays are trays; trays+1 is the equilibrium reboiler.
    pub number: u8,
    pub temperature_k: f64,
    pub liquid_butane_fraction: f64,
    pub vapor_butane_fraction: f64,
    pub liquid_mol_s: f64,
    pub vapor_mol_s: f64,
}
impl DistillationStage {
    fn valid(&self) -> bool {
        bounded(self.temperature_k, 293.15, 400.0)
            && bounded(self.liquid_butane_fraction, 0.0, 1.0)
            && bounded(self.vapor_butane_fraction, 0.0, 1.0)
            && bounded(self.liquid_mol_s, 0.0, 1e9)
            && bounded(self.vapor_mol_s, 0.0, 1e9)
    }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub struct DistillationResult {
    pub spec: DistillationSpec,
    pub stages: Vec<DistillationStage>,
    pub distillate_mol_s: f64,
    pub bottoms_mol_s: f64,
    pub distillate_butane_fraction: f64,
    pub bottoms_butane_fraction: f64,
    pub condenser_temperature_k: f64,
    /// Positive means heat removed from the condenser.
    pub condenser_duty_w: f64,
    /// Positive means heat added to the reboiler.
    pub reboiler_duty_w: f64,
    pub max_component_residual_mol_s: f64,
    pub max_energy_residual_w: f64,
    pub max_equilibrium_residual: f64,
    pub iterations: u32,
}
impl DistillationResult {
    pub fn valid(&self) -> bool {
        self.spec.valid()
            && self.stages.len() == usize::from(self.spec.trays) + 1
            && self
                .stages
                .iter()
                .enumerate()
                .all(|(i, s)| s.number as usize == i + 1 && s.valid())
            && bounded(self.distillate_mol_s, 0.0, 1000.0)
            && bounded(self.bottoms_mol_s, 0.0, 1000.0)
            && bounded(self.distillate_butane_fraction, 0.0, 1.0)
            && bounded(self.bottoms_butane_fraction, 0.0, 1.0)
            && bounded(self.condenser_temperature_k, 293.15, 400.0)
            && bounded(self.condenser_duty_w, -1e15, 1e15)
            && bounded(self.reboiler_duty_w, -1e15, 1e15)
            && bounded(self.max_component_residual_mol_s, 0.0, 1e9)
            && bounded(self.max_energy_residual_w, 0.0, 1e15)
            && bounded(self.max_equilibrium_residual, 0.0, 1e9)
            && self.iterations <= 10_000
    }
}

fn bounded(value: f64, low: f64, high: f64) -> bool {
    value.is_finite() && (low..=high).contains(&value)
}
