//! One authority-owned allowance per online dispatch. Workers never propose fuel debits.
use super::*;
use crate::industry_data::{ExchangeLedger, UtilityLedger};
use exa_model::{utility::GeneratorFuel, UtilityInventory::Fuel};
use exa_process::power::{Demand, PowerBudget, PowerError, PowerNode, PowerRole};

fn fuel(d: &Equipment) -> Option<GeneratorFuel> {
    match d.utility {
        Some(Fuel(mj)) if d.kind == EquipmentKind::Generator && d.enabled => {
            GeneratorFuel::from_millijoules(mj)
        }
        _ => None,
    }
}

pub(in crate::voxel) fn budget(world: &VoxelWorld) -> Result<PowerBudget, PowerError> {
    let nodes: Vec<_> = world
        .terrain
        .equipment
        .values()
        .filter_map(|d| {
            let role = match d.kind {
                EquipmentKind::Cable => PowerRole::Cable,
                EquipmentKind::Generator => PowerRole::Generator {
                    available_mj: fuel(d).map_or(0, GeneratorFuel::available_step_millijoules),
                },
                EquipmentKind::Pump | EquipmentKind::WaterIntake | EquipmentKind::WaterPurifier => {
                    PowerRole::Load
                }
                _ => return None,
            };
            Some(PowerNode {
                id: d.id,
                position: d.origin,
                role,
            })
        })
        .collect();
    PowerBudget::new(&nodes)
}

fn diagnostic(error: PowerError) -> &'static str {
    match error {
        PowerError::Disconnected(_) => "未连接电缆。",
        PowerError::Ambiguous(_) => "连接多个独立电网，供电路径不明确。",
        PowerError::InsufficientPower { .. } => "供电不足。",
        _ => "供电请求无效。",
    }
}

/// Caller supplies audited non-generator changes and the exchange ledger with
/// fluid/heat/work already staged. Apply the utility delta here exactly once.
/// False or Err leaves both facts and allowance unchanged.
pub(in crate::voxel) fn publish(
    world: &mut VoxelWorld,
    budget: &mut PowerBudget,
    demands: &[Demand],
    mut devices: Vec<Equipment>,
    mut ledger: ExchangeLedger,
    delta: UtilityLedger,
) -> Result<bool, String> {
    let candidate = budget.plan(demands).map_err(diagnostic)?;
    let records = &world.terrain.equipment;
    if ledger.utility != world.industry_ledger.utility
        || devices.iter().any(|d| {
            records
                .get(&d.id)
                .is_none_or(|old| old.kind == EquipmentKind::Generator || old.kind != d.kind)
        })
    {
        return Err("供电事务设备或账目无效。".into());
    }
    ledger.utility = ledger
        .utility
        .checked_add(delta)
        .ok_or("供电账目超出范围。")?;
    for debit in candidate.debits() {
        let mut generator = records
            .get(&debit.generator_id)
            .ok_or("发电机不存在。")?
            .clone();
        let mut stock = fuel(&generator).ok_or("发电机不可用。")?;
        // The budget enforces the cumulative step cap across independently
        // published groups. Deduct only this transaction from current stock.
        if !stock.consume_step(debit.energy_mj) {
            return Err("发电机余量不足。".into());
        }
        generator.utility = Some(Fuel(stock.remaining_millijoules()));
        devices.push(generator);
    }
    devices.sort_unstable_by_key(|d| d.id);
    if devices.windows(2).any(|p| p[0].id == p[1].id) || devices.iter().any(|d| !d.valid()) {
        return Err("供电事务设备重复或无效。".into());
    }
    // Merge the sorted changes into a borrowed view, retaining all inactive
    // inventories. Every staged ID above exists and occurs exactly once.
    let mut staged = devices.iter().peekable();
    let after = records
        .iter()
        .map(|(id, old)| staged.next_if(|d| d.id == *id).unwrap_or(old));
    if !ledger.valid_for(after) {
        return Err("供电账目与库存不符。".into());
    }
    let ids: Vec<_> = devices.iter().map(|d| d.id).collect();
    let published = industrial_commit::publish(
        &mut world.terrain.equipment,
        &ids,
        &mut world.industry_revision,
        &mut world.industry_ledger,
        Ok((devices, ledger)),
    );
    if published {
        candidate.commit();
    }
    Ok(published)
}
