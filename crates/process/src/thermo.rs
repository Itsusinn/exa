//! Limited real-fluid package: PR78 n-butane/n-pentane, classical mixing, kij=0.0174.
//!
//! The ideal-gas enthalpy datum is zero at 298.15 K for each component. This is NOT
//! the legacy water datum. No aqueous mixing, solids, critical-region continuation,
//! chemistry, or claim of parity with the complete IChemE property package.
//! See assets/thermo/README.md for data provenance and numerical qualification.

mod data;
mod equilibrium;
mod inverse;
mod pr78;
mod saturation;
#[cfg(test)]
mod tests;

pub use data::{
    amounts_from_materials, materials_from_amounts, BUTANE_MATERIAL, MATERIAL_IDS, MAX_PRESSURE_PA,
    MAX_TEMPERATURE_K, MIN_PRESSURE_PA, MIN_TEMPERATURE_K, MODEL_REVISION, MOLAR_MASS_KG,
    PENTANE_MATERIAL,
};
pub use equilibrium::tp;
pub use inverse::{ph, tv, uv};

pub(crate) use data::design_wilson_k;
use data::{check_pressure, check_temperature};
use pr78::{specified_branch, Evaluation};

#[derive(Clone, Debug)]
pub struct Phase {
    pub amounts: [f64; 2],
    pub molar_volume_m3: f64,
    pub molar_enthalpy_j: f64,
    pub molar_internal_energy_j: f64,
}
impl Phase {
    pub fn moles(&self) -> f64 {
        self.amounts.iter().sum()
    }
    pub fn volume_m3(&self) -> f64 {
        self.moles() * self.molar_volume_m3
    }
    pub fn internal_energy_j(&self) -> f64 {
        self.moles() * self.molar_internal_energy_j
    }
    pub fn enthalpy_j(&self) -> f64 {
        self.moles() * self.molar_enthalpy_j
    }
}

#[derive(Clone, Debug)]
pub struct ThermoState {
    pub temperature_k: f64,
    pub pressure_pa: f64,
    pub liquid: Option<Phase>,
    pub vapor: Option<Phase>,
    pub internal_energy_j: f64,
    pub volume_m3: f64,
    pub enthalpy_j: f64,
}
impl ThermoState {
    pub fn vapor_fraction(&self) -> f64 {
        let gas = self.vapor.as_ref().map_or(0.0, Phase::moles);
        gas / (gas + self.liquid.as_ref().map_or(0.0, Phase::moles))
    }
}

fn phase(e: Evaluation, amounts: [f64; 2], p: f64) -> Phase {
    Phase {
        amounts,
        molar_volume_m3: e.volume,
        molar_enthalpy_j: e.enthalpy,
        molar_internal_energy_j: e.enthalpy - p * e.volume,
    }
}

fn state(
    t: f64,
    p: f64,
    liquid: Option<Phase>,
    vapor: Option<Phase>,
) -> Result<ThermoState, String> {
    let mut result = ThermoState {
        temperature_k: t,
        pressure_pa: p,
        liquid,
        vapor,
        internal_energy_j: 0.0,
        volume_m3: 0.0,
        enthalpy_j: 0.0,
    };
    for phase in [&result.liquid, &result.vapor].into_iter().flatten() {
        result.internal_energy_j += phase.internal_energy_j();
        result.volume_m3 += phase.volume_m3();
        result.enthalpy_j += phase.enthalpy_j();
    }
    if !result.internal_energy_j.is_finite()
        || !result.enthalpy_j.is_finite()
        || !result.volume_m3.is_finite()
        || result.volume_m3 <= 0.0
    {
        return Err("non-finite thermodynamic totals".into());
    }
    Ok(result)
}

/// A specified PR branch used by the steady equilibrium-stage design calculator.
/// This does not perform a flash or change the energy reference of the package.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DesignPhase {
    pub enthalpy_j_mol: f64,
    pub ln_phi: [f64; 2],
    pub volume_m3_mol: f64,
}

pub(crate) fn design_phase(t: f64, p: f64, x0: f64, vapor: bool) -> Result<DesignPhase, String> {
    check_temperature(t)?;
    check_pressure(p)?;
    if !x0.is_finite() || !(0.0..=1.0).contains(&x0) {
        return Err("invalid design phase composition".into());
    }
    let e = specified_branch(t, p, [x0, 1.0 - x0], vapor)?;
    Ok(DesignPhase {
        enthalpy_j_mol: e.enthalpy,
        ln_phi: e.ln_phi,
        volume_m3_mol: e.volume,
    })
}

pub(crate) fn design_phase_stable(t: f64, p: f64, x0: f64, vapor: bool) -> Result<bool, String> {
    let x = [x0, 1.0 - x0];
    let e = specified_branch(t, p, x, vapor)?;
    Ok(equilibrium::stability(t, p, x, e)? >= -2e-8)
}
