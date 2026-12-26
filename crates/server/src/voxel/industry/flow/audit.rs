//! Check a worker proposal without mutating authority records or re-solving the group.
use crate::installation::same_installation;
use crate::process::FlowStep;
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
    same_installation(old, device)
        && device.revision == old.revision
        && device.utility == old.utility
        && device.enabled == old.enabled
        && device.unit_enabled == old.unit_enabled
        && device.opening == old.opening
        && device.pump_reversed == old.pump_reversed
        && device.thermal == old.thermal
}

pub(super) fn validate_conservation(
    equipment: &BTreeMap<u64, Equipment>,
    ids: &[u64],
    step: &FlowStep,
) -> Result<(), &'static str> {
    // Membership was checked above. Preserve both floating-point summation orders.
    step.check_conservation(ids.iter().map(|id| &equipment[id]))
        .map_err(|_| "求解守恒校验失败，物料已保留。")
}
