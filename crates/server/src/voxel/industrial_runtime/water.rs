//! Water machines share the pumps' dispatch budget. They have no hydraulic
//! ports, so a successful transfer never changes another machine's connection.
use super::{
    industry, process, EquipmentKind, EquipmentReading, GameMode, VoxelWorld, STEP_SECONDS,
};
use crate::industry_data::UtilityLedger;
use exa_industry::power::{Demand, PowerBudget};
use exa_model::{
    utility::{
        joules_to_millijoules_ceil, PurifierStock, INTAKE_J_PER_LITER, INTAKE_LITERS_PER_STEP,
        INTAKE_TEMPERATURE_K, PURIFIER_LITERS_PER_SERVING, PURIFIER_MILLIJOULES_PER_SERVING,
    },
    UtilityInventory::DrinkingWater,
};
use exa_simulation::utility::{water_connection, WaterConnectionError};
use std::collections::BTreeMap;

pub(super) struct Step {
    loads: Vec<u64>,
    initial_moles: BTreeMap<u64, f64>,
}

impl Step {
    /// Retain only IDs and the baseline for total net tank flow. The hydraulic
    /// commit cannot add machines, move them or change their controls.
    pub(super) fn begin(world: &VoxelWorld) -> Option<Self> {
        if world.mode != GameMode::Survival {
            return None;
        }
        let records = &world.terrain.equipment;
        let loads: Vec<_> = records
            .iter()
            .filter_map(|(&id, d)| {
                (d.enabled
                    && matches!(
                        d.kind,
                        EquipmentKind::WaterIntake | EquipmentKind::WaterPurifier
                    ))
                .then_some(id)
            })
            .collect();
        if loads.is_empty() {
            return None;
        }
        let initial_moles = records
            .iter()
            .filter(|(_, d)| d.kind == EquipmentKind::Tank)
            .map(|(&id, d)| (id, process::water_moles(d)))
            .collect();
        Some(Self {
            loads,
            initial_moles,
        })
    }

    pub(super) fn advance(self, world: &mut VoxelWorld, mut power: Option<&mut PowerBudget>) {
        // Query the current Grid once in ID order before publication invalidates
        // its spatial index. Inventory, fuel and ledger are read per transaction.
        let connections: Vec<_> = self
            .loads
            .into_iter()
            .map(|id| {
                let d = &world.terrain.equipment[&id];
                (id, water_connection(&world.terrain, d.kind, d.origin))
            })
            .collect();
        for (id, connection) in connections {
            let result = (|| {
                let budget = power.as_deref_mut().ok_or("供电网络无效。")?;
                let tank_id = connection.map_err(connection_error)?.tank_id;
                let initial = *self.initial_moles.get(&tank_id).ok_or("常压罐身份无效。")?;
                transfer(world, budget, id, tank_id, initial)
            })();
            if let Err(reason) = result {
                world.pause_group(&[id], &reason);
            }
        }
    }
}

fn connection_error(error: WaterConnectionError) -> &'static str {
    use WaterConnectionError::*;
    match error {
        MissingTank => "需紧贴常压罐底层侧面。",
        AmbiguousTank => "相邻常压罐不唯一。",
        UnknownArea => "周围区域未知。",
        MissingWater => "无可用水源，请检查水面遮挡。",
        WrongKind | OutOfBounds => "设备类型或位置无效。",
    }
}

fn book(total: &mut f64, amount: f64) -> Result<(), String> {
    let next = *total + amount;
    // Even a finite ledger can be too large to represent another dose.
    if !next.is_finite() || next <= *total {
        return Err("原水账目超出范围。".into());
    }
    *total = next;
    Ok(())
}

fn transfer(
    world: &mut VoxelWorld,
    budget: &mut PowerBudget,
    id: u64,
    tank_id: u64,
    initial_moles: f64,
) -> Result<(), String> {
    let records = &world.terrain.equipment;
    let mut machine = records[&id].clone();
    let old = &records[&tank_id];
    if machine.id != id || old.id != tank_id || !machine.valid() || !world.industry.ledger().valid()
    {
        return Err("设备或工业账目无效。".into());
    }
    if old
        .contents
        .iter()
        .any(|c| c.material != process::WATER_MATERIAL)
    {
        return Err("常压罐物料未知，已保留。".into());
    }
    let mut tank = old.clone();
    let mut ledger = world.industry.ledger();
    let mut delta = UtilityLedger::default();
    let (energy_mj, status) = match machine.kind {
        EquipmentKind::WaterIntake => {
            let dose =
                process::fill_water_up_to(&mut tank, INTAKE_LITERS_PER_STEP, INTAKE_TEMPERATURE_K)
                    .map_err(|_| "常压罐已满或无法接收原水。")?;
            book(&mut ledger.injected_moles, dose.moles)?;
            book(&mut ledger.injected_energy_j, dose.energy_j)?;
            delta.intake_mj = joules_to_millijoules_ceil(dose.liters * INTAKE_J_PER_LITER)
                .filter(|&mj| mj > 0)
                .ok_or("取水耗电量无效。")?;
            (delta.intake_mj, "取水中")
        }
        EquipmentKind::WaterPurifier => {
            let Some(DrinkingWater(n)) = machine.utility else {
                return Err("净水库存无效。".into());
            };
            let mut stock = PurifierStock::from_servings(n).ok_or("净水库存无效。")?;
            if !stock.produce_one() {
                return Err("饮用水库存已满。".into());
            }
            let dose = process::withdraw_water_exact(&mut tank, PURIFIER_LITERS_PER_SERVING)
                .map_err(|_| "罐内原水不足一份或状态异常。")?;
            book(&mut ledger.drained_moles, dose.moles)?;
            book(&mut ledger.drained_energy_j, dose.energy_j)?;
            machine.utility = Some(DrinkingWater(stock.servings()));
            delta.purifier_mj = PURIFIER_MILLIJOULES_PER_SERVING;
            delta.produced = 1;
            (delta.purifier_mj, "净水中")
        }
        _ => return Err("设备类型无效。".into()),
    };
    machine.reading = Some(EquipmentReading {
        status: status.into(),
        temperature_k: None,
        pressure_pa: None,
        volume_m3: 0.0,
        capacity_m3: 0.0,
        flow_m3_s: 0.0,
        thermal: None,
    });
    // The status describes the pipe circuit. The tank rate includes pipes
    // and all successful external transfers in this dispatch, never old flow.
    let pipe_status = old.reading.as_ref().map_or("管路待测", |r| &r.status);
    tank.reading = Some(
        process::water_tank_reading(&tank, initial_moles, STEP_SECONDS, pipe_status)
            .map_err(|_| "常压罐读数无效。")?,
    );
    let demand = Demand {
        load_id: id,
        energy_mj,
    };
    if !industry::power::publish(
        &mut world.terrain.equipment,
        &mut world.industry,
        budget,
        &[demand],
        vec![machine, tank],
        ledger,
        delta,
    )? {
        return Err("工业状态未能提交。".into());
    }
    Ok(())
}
