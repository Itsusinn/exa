//! Embedded component data, material conversion and the supported solve domain.

use exa_model::MaterialAmount;
use serde::Deserialize;
use std::sync::OnceLock;

pub const BUTANE_MATERIAL: &str = "icheme:n_butane";
pub const PENTANE_MATERIAL: &str = "icheme:n_pentane";
pub const MATERIAL_IDS: [&str; 2] = [BUTANE_MATERIAL, PENTANE_MATERIAL];
pub const MOLAR_MASS_KG: [f64; 2] = [0.0581222, 0.07214878];
pub const MODEL_REVISION: &str = "butane-pentane-pr78-cp298-r1";
pub const MIN_TEMPERATURE_K: f64 = 293.15;
pub const MAX_TEMPERATURE_K: f64 = 400.0;
pub const MIN_PRESSURE_PA: f64 = 1.0;
pub const MAX_PRESSURE_PA: f64 = 2_000_000.0;
pub(super) const R: f64 = 8.31446261815324;

pub fn amounts_from_materials(materials: &[MaterialAmount]) -> Result<[f64; 2], String> {
    let mut result = [0.0; 2];
    for material in materials {
        let i = MATERIAL_IDS
            .iter()
            .position(|id| *id == material.material)
            .ok_or("unsupported material in hydrocarbon package")?;
        if !material.moles.is_finite() || material.moles < 0.0 {
            return Err("invalid material amount".into());
        }
        result[i] += material.moles;
    }
    if result.iter().any(|n| !n.is_finite()) {
        return Err("material amount overflow".into());
    }
    Ok(result)
}

pub fn materials_from_amounts(amounts: [f64; 2]) -> Vec<MaterialAmount> {
    amounts
        .into_iter()
        .enumerate()
        .filter(|(_, n)| *n > 0.0)
        .map(|(i, moles)| MaterialAmount {
            material: MATERIAL_IDS[i].into(),
            moles,
        })
        .collect()
}

#[derive(Deserialize)]
pub(super) struct Property {
    pub(super) ideal_gas_cp: HeatCapacity,
    models: Models,
}

#[derive(Deserialize)]
pub(super) struct HeatCapacity {
    pub(super) reference_kelvin: f64,
    pub(super) coefficients: [f64; 6],
}

#[derive(Deserialize)]
struct Models {
    pr78: Critical,
}

#[derive(Deserialize)]
struct Critical {
    critical_temperature_kelvin: f64,
    critical_pressure_pascal: f64,
    acentric_factor: f64,
}

pub(super) fn properties() -> Result<&'static [Property; 2], String> {
    static DATA: OnceLock<Result<[Property; 2], String>> = OnceLock::new();
    DATA.get_or_init(|| {
        Ok([
            serde_json::from_str(include_str!("../../assets/thermo/n_butane.json"))
                .map_err(|e| format!("butane property data: {e}"))?,
            serde_json::from_str(include_str!("../../assets/thermo/n_pentane.json"))
                .map_err(|e| format!("pentane property data: {e}"))?,
        ])
    })
    .as_ref()
    .map_err(Clone::clone)
}

pub(super) fn normalize(amounts: [f64; 2]) -> Result<([f64; 2], f64), String> {
    let total: f64 = amounts.iter().sum();
    if amounts.iter().any(|n| !n.is_finite() || *n < 0.0) || !total.is_finite() || total <= 0.0 {
        return Err("thermodynamic solve requires positive finite material".into());
    }
    Ok((amounts.map(|n| n / total), total))
}

// A trace component remains part of the binary flash until its fraction is exactly zero.
pub(super) fn pure_component(z: [f64; 2]) -> Option<usize> {
    if z[0] == 0.0 {
        Some(1)
    } else if z[1] == 0.0 {
        Some(0)
    } else {
        None
    }
}

pub(super) fn check_temperature(t: f64) -> Result<(), String> {
    if !t.is_finite() || !(MIN_TEMPERATURE_K..=MAX_TEMPERATURE_K).contains(&t) {
        return Err("hydrocarbon temperature outside supported 293.15–400 K range".into());
    }
    Ok(())
}

pub(super) fn check_pressure(p: f64) -> Result<(), String> {
    if !p.is_finite() || !(MIN_PRESSURE_PA..=MAX_PRESSURE_PA).contains(&p) {
        return Err("hydrocarbon pressure outside supported 1 Pa–2 MPa range".into());
    }
    Ok(())
}

type PureParameters = ([f64; 2], [f64; 2], [f64; 2]);

pub(super) fn pure_parameters(t: f64) -> Result<PureParameters, String> {
    let mut a = [0.0; 2];
    let mut da = [0.0; 2];
    let mut b = [0.0; 2];
    for (i, property) in properties()?.iter().enumerate() {
        let c = &property.models.pr78;
        let tc = c.critical_temperature_kelvin;
        let pc = c.critical_pressure_pascal;
        let w = c.acentric_factor;
        let kappa = 0.37464 + 1.54226 * w - 0.26992 * w * w;
        let alpha_root = 1.0 + kappa * (1.0 - (t / tc).sqrt());
        let ac = 0.45724 * R * R * tc * tc / pc;
        a[i] = ac * alpha_root * alpha_root;
        da[i] = -ac * kappa * alpha_root / (t * tc).sqrt();
        b[i] = 0.07780 * R * tc / pc;
    }
    Ok((a, da, b))
}

pub(super) fn ideal_enthalpy(t: f64, x: [f64; 2]) -> Result<f64, String> {
    let ideal_h: f64 = properties()?
        .iter()
        .enumerate()
        .map(|(i, property)| {
            let dt = t - property.ideal_gas_cp.reference_kelvin;
            x[i] * property
                .ideal_gas_cp
                .coefficients
                .iter()
                .enumerate()
                .map(|(power, coefficient)| {
                    coefficient * dt.powi(power as i32 + 1) / (power + 1) as f64
                })
                .sum::<f64>()
        })
        .sum();
    Ok(ideal_h)
}

impl Critical {
    fn wilson_exponent(&self, t: f64) -> f64 {
        5.373 * (1.0 + self.acentric_factor) * (1.0 - self.critical_temperature_kelvin / t)
    }
}

// Keep the flash initialization in log space to preserve its rounding.
pub(super) fn initial_ln_k(t: f64, p: f64) -> Result<[f64; 2], String> {
    let mut ln_k = [0.0; 2];
    for (i, property) in properties()?.iter().enumerate() {
        let c = &property.models.pr78;
        ln_k[i] = (c.critical_pressure_pascal / p).ln() + c.wilson_exponent(t);
    }
    Ok(ln_k)
}

/// Wilson estimate is used only to initialize the rigorous phi-phi bubble solve.
pub(crate) fn design_wilson_k(t: f64, p: f64) -> Result<[f64; 2], String> {
    let data = properties()?;
    Ok(std::array::from_fn(|i| {
        let c = &data[i].models.pr78;
        c.critical_pressure_pascal / p * c.wilson_exponent(t).exp()
    }))
}
