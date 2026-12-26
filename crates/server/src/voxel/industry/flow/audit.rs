//! Check a worker proposal without mutating authority records or re-solving the group.
use crate::process::{stored_energy_j, FlowStep};
use exa_model::Equipment;
use std::collections::BTreeMap;

pub(super) fn validate_members(
    equipment: &BTreeMap<u64, Equipment>,
    ids: &[u64],
    step: &FlowStep,
) -> Result<(), &'static str> {
    if step.devices.len() != ids.len() || !step.pump_work_j.is_finite() || step.pump_work_j < 0.0 {
        return Err("无效求解结果，物料已保留。");
    }

    const CHANGED: &str = "求解结果改变设备身份或设置。";
    // Equal counts and one visit per authority slot imply complete membership.
    let mut seen = vec![false; ids.len()];
    for device in &step.devices {
        let old = equipment.get(&device.id).ok_or("求解设备身份已变化。")?;
        let index = ids.binary_search(&device.id).map_err(|_| CHANGED)?;
        if seen[index] || !device.valid() || !same_settings(device, old) {
            return Err(CHANGED);
        }
        seen[index] = true;
    }
    Ok(())
}

// Only contents, internal energy and readings may change. Geometry alone omits
// controls, utility stocks and parts of the original construction specification.
fn same_settings(device: &Equipment, old: &Equipment) -> bool {
    device.revision == old.revision
        && device.kind == old.kind
        && device.origin == old.origin
        && device.axis == old.axis
        && device.pipe_ends == old.pipe_ends
        && device.tank_size == old.tank_size
        && device.column_design == old.column_design
        && device.utility == old.utility
        && device.enabled == old.enabled
        && device.unit_enabled == old.unit_enabled
        && device.opening == old.opening
        && device.pump_reversed == old.pump_reversed
        && device.thermal == old.thermal
}

struct Totals<'a> {
    moles: BTreeMap<&'a str, f64>,
    energy_j: f64,
}

fn totals<'a>(devices: impl Iterator<Item = &'a Equipment>) -> Totals<'a> {
    let mut moles = BTreeMap::new();
    let energy_j = devices
        .map(|device| {
            for component in &device.contents {
                *moles.entry(component.material.as_str()).or_default() += component.moles;
            }
            stored_energy_j(device)
        })
        .sum();
    Totals { moles, energy_j }
}

fn close(a: f64, b: f64) -> bool {
    a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-8 * a.abs().max(b.abs()).max(1.0)
}

pub(super) fn validate_conservation(
    equipment: &BTreeMap<u64, Equipment>,
    ids: &[u64],
    step: &FlowStep,
) -> Result<(), &'static str> {
    // Membership was checked above. Preserve both floating-point summation orders.
    let before = totals(ids.iter().map(|id| &equipment[id]));
    let after = totals(step.devices.iter());
    if before.moles.keys().chain(after.moles.keys()).any(|key| {
        !close(
            *before.moles.get(key).unwrap_or(&0.0),
            *after.moles.get(key).unwrap_or(&0.0),
        )
    }) || !close(after.energy_j, before.energy_j + step.pump_work_j)
    {
        return Err("求解守恒校验失败，物料已保留。");
    }
    Ok(())
}
