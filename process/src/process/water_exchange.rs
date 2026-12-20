//! External transfers at the open tank. The caller owns the exchange ledger.
use super::{
    stored_energy_j, tank_capacity_m3, validate, volume, water_moles, Equipment, EquipmentKind,
    MaterialAmount, WATER_DENSITY_KG_M3, WATER_HEAT_CAPACITY_J_KG_K, WATER_MATERIAL,
    WATER_MOLAR_MASS_KG,
};

/// Positive magnitudes. Add these to the supply ledger for [fill_water_up_to]
/// or to the discharge ledger for [withdraw_water_exact]. Moles and joules are
/// differences of stored facts, including the changing gravitational energy.
/// Liters describe the accepted dose (1 kg/L in this model). Its difference
/// from the measured mole transfer is limited to 1e-9 relative, even for small
/// doses. This check never grants extra capacity or waives a shortage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterExchange {
    pub liters: f64,
    pub moles: f64,
    pub energy_j: f64,
}

fn check_request(tank: &Equipment, liters: f64) -> Result<(), String> {
    validate(tank)?;
    if tank.kind != EquipmentKind::Tank || !liters.is_finite() || liters <= 0.0 {
        return Err("expected an open tank and a positive finite water dose".into());
    }
    Ok(())
}

// Repeated subtraction in moles can leave an exact batch one dose short.
// Use whole doses only when they reproduce the current fact bit for bit.
// Off-grid inventories (e.g. after pumping) retain every remaining mole.
fn shifted_moles(before: f64, signed_liters: f64) -> f64 {
    let dose = signed_liters.abs();
    let count = (before * WATER_MOLAR_MASS_KG / dose).round();
    if count * dose / WATER_MOLAR_MASS_KG == before {
        (count + signed_liters.signum()) * dose / WATER_MOLAR_MASS_KG
    } else {
        before + signed_liters / WATER_MOLAR_MASS_KG
    }
}

/// Accept at most `max_liters` at 273.15–373.15 K, mixing with the existing
/// water. A full tank or invalid request fails without changing any facts.
pub fn fill_water_up_to(
    tank: &mut Equipment,
    max_liters: f64,
    temperature_k: f64,
) -> Result<WaterExchange, String> {
    check_request(tank, max_liters)?;
    if !(273.15..=373.15).contains(&temperature_k) {
        return Err("water supply outside 273.15–373.15 K".into());
    }
    let before = water_moles(tank);
    let capacity = tank_capacity_m3(tank);
    let mut full = capacity * WATER_DENSITY_KG_M3 / WATER_MOLAR_MASS_KG;
    // Do not spend the legacy validator's roundoff allowance on new water.
    if full * WATER_MOLAR_MASS_KG / WATER_DENSITY_KG_M3 > capacity {
        full = full.next_down();
    }
    let room = (capacity - volume(tank)) * WATER_DENSITY_KG_M3;
    if before >= full || room <= 0.0 {
        return Err("water tank is full".into());
    }
    let after = shifted_moles(before, max_liters).min(full);
    let liters = max_liters
        .min(room)
        .min((full - before) * WATER_MOLAR_MASS_KG);
    let specific_energy = WATER_HEAT_CAPACITY_J_KG_K * (temperature_k - 273.15);
    let energy = tank.internal_energy_j + (after - before) * WATER_MOLAR_MASS_KG * specific_energy;
    commit(tank, liters, after, energy)
}

/// Draw exactly `liters` from the bottom, including water below the side
/// nozzle. Reject a shortage in stored moles without a tolerance. Remaining
/// liquid keeps its mixed temperature. An exact full draw clears the tank.
pub fn withdraw_water_exact(tank: &mut Equipment, liters: f64) -> Result<WaterExchange, String> {
    check_request(tank, liters)?;
    let before = water_moles(tank);
    let after = if liters == before * WATER_MOLAR_MASS_KG {
        // Converting the measured inventory back to moles can round up.
        0.0
    } else if liters / WATER_MOLAR_MASS_KG > before {
        return Err("insufficient water for a complete dose".into());
    } else {
        shifted_moles(before, -liters)
    };
    let energy = tank.internal_energy_j * (after / before);
    commit(tank, -liters, after, energy)
}

fn commit(
    tank: &mut Equipment,
    signed_liters: f64,
    after: f64,
    energy: f64,
) -> Result<WaterExchange, String> {
    let direction = signed_liters.signum();
    let liters = signed_liters.abs();
    let moles = direction * (after - water_moles(tank));
    if after < 0.0
        || liters <= f64::EPSILON * tank_capacity_m3(tank) * WATER_DENSITY_KG_M3
        || !moles.is_finite()
        || moles <= 0.0
        || (moles * WATER_MOLAR_MASS_KG - liters).abs() > liters * 1e-9
    {
        return Err("water dose cannot be represented accurately".into());
    }

    let mut next = tank.clone();
    next.reading = None;
    next.contents.clear();
    next.internal_energy_j = energy;
    if after > 0.0 {
        next.contents.push(MaterialAmount {
            material: WATER_MATERIAL.into(),
            moles: after,
        });
        // The validated mixture cannot exceed boiling. A rounded product
        // divided back by its heat capacity can still land just above 100.
        let capacity = after * WATER_MOLAR_MASS_KG * WATER_HEAT_CAPACITY_J_KG_K;
        if energy / capacity > 100.0 && energy <= capacity * 100.0 * (1.0 + 8.0 * f64::EPSILON) {
            next.internal_energy_j = (capacity * 100.0).next_down();
        }
    }
    validate(&next)?;
    let energy_j = direction * (stored_energy_j(&next) - stored_energy_j(tank));
    if !energy_j.is_finite() || energy_j <= 0.0 {
        return Err("water energy transfer cannot be represented".into());
    }
    *tank = next;
    Ok(WaterExchange {
        liters,
        moles,
        energy_j,
    })
}

#[cfg(test)]
mod tests;
