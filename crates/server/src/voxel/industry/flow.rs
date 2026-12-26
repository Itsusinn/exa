//! Validate and publish process results against the authority-owned equipment set.
use super::*;
use crate::voxel::subsystems::IndustryState;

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
        if step.devices.len() != ids.len()
            || !step.pump_work_j.is_finite()
            || step.pump_work_j < 0.0
        {
            return Err("无效求解结果，物料已保留。".into());
        }
        let mut seen = BTreeSet::new();
        for device in &step.devices {
            let old = equipment.get(&device.id).ok_or("求解设备身份已变化。")?;
            if ids.binary_search(&device.id).is_err()
                || !seen.insert(device.id)
                || !device.valid()
                || device.revision != old.revision
                || device.kind != old.kind
                || device.origin != old.origin
                || device.axis != old.axis
                || device.pipe_ends != old.pipe_ends
                || device.tank_size != old.tank_size
                || device.column_design != old.column_design
                || device.utility != old.utility
                || device.enabled != old.enabled
                || device.unit_enabled != old.unit_enabled
                || device.opening != old.opening
                || device.pump_reversed != old.pump_reversed
                || device.thermal != old.thermal
            {
                return Err("求解结果改变设备身份或设置。".into());
            }
        }
        let totals = |devices: Vec<&Equipment>| {
            let mut moles = BTreeMap::<String, f64>::new();
            for e in &devices {
                for c in &e.contents {
                    *moles.entry(c.material.clone()).or_default() += c.moles;
                }
            }
            (
                moles,
                devices
                    .into_iter()
                    .map(crate::process::stored_energy_j)
                    .sum::<f64>(),
            )
        };
        let (before, energy_before) = totals(ids.iter().map(|id| &equipment[id]).collect());
        let (after, energy_after) = totals(step.devices.iter().collect());
        let close = |a: f64, b: f64| {
            a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-8 * a.abs().max(b.abs()).max(1.0)
        };
        if before.keys().chain(after.keys()).any(|key| {
            !close(
                *before.get(key).unwrap_or(&0.0),
                *after.get(key).unwrap_or(&0.0),
            )
        }) || !close(energy_after, energy_before + step.pump_work_j)
        {
            return Err("求解守恒校验失败，物料已保留。".into());
        }
        let mut ledger = industry.ledger();
        ledger.pump_work_j += step.pump_work_j;
        if !ledger.valid() {
            return Err("工业账目超出范围。".into());
        }
        let demands = if mode == GameMode::Survival {
            crate::process::pump_demands(&step, industrial_runtime::STEP_SECONDS)?
        } else {
            Vec::new()
        };
        for d in &mut step.devices {
            if let Some(t) = d.reading.as_mut().and_then(|r| r.thermal.as_mut()) {
                // Identical observations retain their timestamp, avoiding idle broadcasts.
                if let Some(old) = equipment
                    .get(&d.id)
                    .and_then(|e| e.reading.as_ref())
                    .and_then(|r| r.thermal.as_ref())
                {
                    t.sampled_at_tick = old.sampled_at_tick;
                }
                if equipment
                    .get(&d.id)
                    .and_then(|e| e.reading.as_ref())
                    .and_then(|r| r.thermal.as_ref())
                    != Some(t)
                {
                    t.sampled_at_tick = tick;
                }
            }
        }
        if step.pump_work_j == 0.0 && step.devices.iter().all(|e| equipment.get(&e.id) == Some(e)) {
            return Ok(true);
        }
        if !demands.is_empty() {
            let pump_mj = demands
                .iter()
                .try_fold(0_u64, |sum, d| sum.checked_add(d.energy_mj))
                .ok_or("泵耗电量超出范围。")?;
            return power::publish(
                equipment,
                industry,
                budget.ok_or("供电网络无效。")?,
                &demands,
                step.devices,
                ledger,
                crate::industry_data::UtilityLedger {
                    pump_mj,
                    ..Default::default()
                },
            );
        }
        // Keep the floating point audit in process order, then align with authority IDs.
        step.devices.sort_unstable_by_key(|d| d.id);
        Ok(industry.publish(equipment, ids, Ok((step.devices, ledger))))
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
