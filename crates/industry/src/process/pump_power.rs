//! Meter a completed hydraulic proposal without changing its energy ledger.
use super::{FlowStep, MAX_FLOW, PUMP_PRESSURE_PA};
use crate::power::Demand;
use exa_model::{
    utility::joules_to_millijoules_ceil, Equipment, EquipmentKind, OperatingState, MAX_EQUIPMENT,
};
use std::collections::BTreeSet;

/// Hydraulic output from the published mean rate, before rounding electrical demand.
pub fn pump_hydraulic_power_w(device: &Equipment) -> Option<f64> {
    let reading = device.reading.as_ref()?;
    if device.kind != EquipmentKind::Pump || !reading.valid() {
        return None;
    }
    let flow = reading.flow_m3_s;
    if flow == 0.0 {
        return matches!(reading.status.as_str(), "idle" | "closed" | "disconnected")
            .then_some(0.0);
    }
    // A splitter sums both accepted outlet transfers on its inlet. Allow
    // the branch solver's 1e-10 m³/s node balance threshold at the cap.
    (device.enabled
        && flow.is_sign_negative() == device.pump_reversed
        && reading.status == OperatingState::Flowing.status()
        && flow.abs() <= MAX_FLOW + 1e-10)
        .then_some(flow.abs() * PUMP_PRESSURE_PA)
}

/// Pass one complete group and the original time step used by [super::Group::solve].
/// Submit all returned loads together to [crate::power::PowerBudget::plan],
/// skipping that call entirely when no pump did work.
pub fn pump_demands(step: &FlowStep, dt_s: f64) -> Result<Vec<Demand>, String> {
    if step.devices.is_empty()
        || step.devices.len() > MAX_EQUIPMENT
        || !dt_s.is_finite()
        || dt_s <= 0.0
        || dt_s > 0.2
    {
        return Err("invalid pump metering step or equipment count".into());
    }
    if !step.pump_work_j.is_finite() || step.pump_work_j < 0.0 {
        return Err("invalid total pump work".into());
    }

    let mut seen = BTreeSet::new();
    let mut demands = Vec::new();
    let mut total_j = 0.0;
    for device in &step.devices {
        if device.id == 0 || device.id > i64::MAX as u64 || !seen.insert(device.id) {
            return Err("invalid or duplicate metered equipment ID".into());
        }
        let reading = device
            .reading
            .as_ref()
            .filter(|r| r.valid())
            .ok_or("missing or invalid solved equipment reading")?;
        if device.kind != EquipmentKind::Pump || reading.flow_m3_s == 0.0 {
            continue;
        }
        let power = pump_hydraulic_power_w(device)
            .ok_or_else(|| format!("inconsistent flow through pump {}", device.id))?;
        // Even after a shorter thermal retry the reported rate is averaged
        // over the original dt. Each series pump contributes its own head.
        let work_j = power * dt_s;
        let energy_mj = joules_to_millijoules_ceil(work_j)
            .filter(|&mj| mj > 0)
            .ok_or("unrepresentable pump work")?;
        total_j += work_j;
        demands.push(Demand {
            load_id: device.id,
            energy_mj,
        });
    }

    // Compare unrounded joules. Allow only relative floating-point error from
    // reconstructing volumes and summing in a different order, never a floor.
    let tolerance = (demands.len() + 4) as f64 * 2.0 * f64::EPSILON * total_j;
    if (total_j - step.pump_work_j).abs() > tolerance {
        return Err("metered pump work disagrees with process step".into());
    }
    demands.sort_unstable_by_key(|d| d.load_id);
    Ok(demands)
}

#[cfg(test)]
mod tests;
