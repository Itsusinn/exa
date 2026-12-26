//! Validate and publish process results against the authority-owned equipment set.
use super::*;
use crate::industry_data::UtilityLedger;
use crate::voxel::subsystems::IndustryState;
use exa_process::power::Demand;

mod audit;
#[cfg(test)]
mod tests;

impl VoxelWorld {
    /// No task owns a mutable world reference. The caller runs this immutable batch off-thread.
    pub fn industry_input(&self) -> Option<(u64, Vec<Equipment>)> {
        (!self.terrain.equipment.is_empty()).then(|| {
            (
                self.industry.revision(),
                self.terrain.equipment.values().cloned().collect(),
            )
        })
    }

    pub fn apply_industry_result(
        &mut self,
        expected: u64,
        result: Result<crate::process::FlowStep, String>,
    ) -> bool {
        /* Admit a global result only at its exact revision.
         * Origin Rust: if expected != self.industry.revision() {
         *             return false;
         *         }
         */
        let Some(result) =
            industrial_commit::at_revision(expected, self.industry.revision(), result)
        else {
            return false;
        };
        let ids = self.terrain.equipment.keys().copied().collect::<Vec<_>>();
        self.commit_group(&ids, result)
    }

    // ids is the authority's sorted membership, never supplied by a worker.
    pub(in crate::voxel) fn commit_group(
        &mut self,
        ids: &[u64],
        result: Result<crate::process::FlowStep, String>,
    ) -> bool {
        // The legacy global entry point has no online dispatch or power allowance.
        if self.mode == GameMode::Survival
            && result.as_ref().is_ok_and(|step| step.pump_work_j > 0.0)
        {
            return false;
        }
        match result.and_then(|step| self.commit_flow(ids, step, None)) {
            Ok(published) => published,
            Err(error) => self.pause_group(ids, &error),
        }
    }

    // Errors are never a successful commit, even if the diagnostic was already visible.
    pub(in crate::voxel) fn commit_flow(
        &mut self,
        ids: &[u64],
        step: crate::process::FlowStep,
        budget: Option<&mut exa_process::power::PowerBudget>,
    ) -> Result<bool, String> {
        Self::commit_flow_state(
            &mut self.terrain.equipment,
            &mut self.industry,
            self.mode,
            self.tick,
            ids,
            step,
            budget,
        )
    }

    fn commit_flow_state(
        equipment: &mut BTreeMap<u64, Equipment>,
        industry: &mut IndustryState,
        mode: GameMode,
        tick: u64,
        ids: &[u64],
        mut step: crate::process::FlowStep,
        budget: Option<&mut exa_process::power::PowerBudget>,
    ) -> Result<bool, String> {
        if industry.revision() >= i64::MAX as u64 {
            return Ok(false);
        }
        audit::validate_members(equipment, ids, &step)?;
        audit::validate_conservation(equipment, ids, &step)?;

        let mut ledger = industry.ledger();
        ledger.pump_work_j += step.pump_work_j;
        if !ledger.valid() {
            return Err("工业账目超出范围。".into());
        }

        // Meter even an apparently idle survival step before allowing the group to sleep.
        let demands = if mode == GameMode::Survival {
            crate::process::pump_demands(&step, industrial_runtime::STEP_SECONDS)?
        } else {
            Vec::new()
        };
        stamp_thermal_readings(equipment, &mut step.devices, tick);
        if step.pump_work_j == 0.0 && step.devices.iter().all(|e| equipment.get(&e.id) == Some(e)) {
            return Ok(true);
        }

        if demands.is_empty() {
            // Align with authority IDs only after auditing the original process order.
            step.devices.sort_unstable_by_key(|d| d.id);
            return Ok(industry.publish(equipment, ids, Ok((step.devices, ledger))));
        }

        let charge = pump_charge(&demands)?;
        power::publish(
            equipment,
            industry,
            budget.ok_or("供电网络无效。")?,
            &demands,
            step.devices,
            ledger,
            charge,
        )
    }

    pub(in crate::voxel) fn pause_group(&mut self, ids: &[u64], error: &str) -> bool {
        Self::pause_group_state(&mut self.terrain.equipment, &mut self.industry, ids, error)
    }

    fn pause_group_state(
        equipment: &mut BTreeMap<u64, Equipment>,
        industry: &mut IndustryState,
        ids: &[u64],
        error: &str,
    ) -> bool {
        if industry.revision() >= i64::MAX as u64 {
            return false;
        }
        let reading = EquipmentReading {
            temperature_k: None,
            pressure_pa: None,
            volume_m3: 0.0,
            capacity_m3: 0.0,
            flow_m3_s: 0.0,
            status: OperatingState::Paused(error).status(),
            thermal: None,
        };
        if ids
            .iter()
            .map(|id| &equipment[id])
            .all(|e| e.reading.as_ref() == Some(&reading))
        {
            return true;
        }
        industry.publish(equipment, ids, Err(vec![reading; ids.len()]))
    }
}

fn stamp_thermal_readings(
    equipment: &BTreeMap<u64, Equipment>,
    devices: &mut [Equipment],
    tick: u64,
) {
    for device in devices {
        let Some(sample) = device.reading.as_mut().and_then(|r| r.thermal.as_mut()) else {
            continue;
        };
        // Ignore worker timestamps. Identical observations retain the authority timestamp.
        if let Some(old) = equipment[&device.id]
            .reading
            .as_ref()
            .and_then(|r| r.thermal.as_ref())
        {
            sample.sampled_at_tick = old.sampled_at_tick;
            if sample == old {
                continue;
            }
        }
        sample.sampled_at_tick = tick;
    }
}

fn pump_charge(demands: &[Demand]) -> Result<UtilityLedger, &'static str> {
    let pump_mj = demands
        .iter()
        .try_fold(0_u64, |sum, d| sum.checked_add(d.energy_mj))
        .ok_or("泵耗电量超出范围。")?;
    Ok(UtilityLedger {
        pump_mj,
        ..Default::default()
    })
}
