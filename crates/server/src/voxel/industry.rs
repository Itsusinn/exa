//! Authoritative equipment transactions and atomic publication of background fluid results.
use super::subsystems::IndustryState;
use super::*;
pub(super) mod power;
use exa_simulation::{
    equipment::{collision_boxes, occupied_cells, placement_origin_configured, WorldHit},
    inventory::insert,
    HEIGHT, RADIUS,
};

impl VoxelWorld {
    // Only after the live crosshair missed. The static comparison can
    // explain a lost hit but never returns a surface or selects a port.
    pub(super) fn construction_miss(
        &self,
        feet: [f32; 3],
        yaw: f32,
        pitch: f32,
        fallback: &'static str,
    ) -> anyhow::Error {
        if exa_simulation::equipment::target(&self.terrain, feet, yaw, pitch).is_some() {
            anyhow::anyhow!("视线被车辆、驾驶员或居民挡住。")
        } else {
            anyhow::Error::msg(fallback)
        }
    }

    pub(super) fn equipment_target(
        &self,
        viewer: u32,
        p: &Player,
        yaw: f32,
        pitch: f32,
    ) -> Option<WorldHit> {
        let feet = p.character.body.position;
        self.frontier
            .with_interaction(self.mode, viewer, feet, |view| {
                view.target(&self.terrain, feet, yaw, pitch)
            })?
    }

    pub(super) fn industry_kit(&mut self, id: u32) -> Result<()> {
        let p = self.players.get_mut(&id).context("玩家尚未连接。")?;
        let mut bag = p.character.inventory.clone();
        for stack in &self.gameplay.industry_kit {
            anyhow::ensure!(
                insert(
                    self.registry.stack_limit(&stack.item),
                    &mut bag.slots,
                    &InventoryEntry {
                        instance: None,
                        item_id: stack.item.clone(),
                        quantity: stack.quantity
                    }
                ) == stack.quantity,
                "物品栏空间不足，未领取任何工业补给。"
            );
        }
        bag.revision = inventory::next_revision(bag.revision)?;
        p.character.inventory = bag;
        Ok(())
    }

    pub fn equipment_command(&mut self, player: u32, command: EquipmentCommand) {
        if let EquipmentCommand::Utility(request) = command {
            self.utility_command(player, request);
            return;
        }
        if self.mode == GameMode::Survival
            && !self.is_seated_survivor(player)
            && matches!(
                command,
                EquipmentCommand::Place { .. }
                    | EquipmentCommand::Remove { .. }
                    | EquipmentCommand::BeginPipe { .. }
                    | EquipmentCommand::LayPipe { .. }
            )
        {
            if let Some(p) = self.players.get_mut(&player) {
                p.actions.rest = None;
            }
        }
        if let EquipmentCommand::CheckAssembly {
            request_id,
            id,
            revision,
            yaw,
            pitch,
        } = command
        {
            self.check_assembly(player, request_id, id, revision, yaw, pitch);
            return;
        }
        if matches!(
            command,
            EquipmentCommand::BeginPipe { .. }
                | EquipmentCommand::LayPipe { .. }
                | EquipmentCommand::CancelPipe { .. }
        ) {
            self.pipe_command(player, command);
            return;
        }
        let result = self.apply_equipment_command(player, command);
        if let Some(p) = self.players.get_mut(&player) {
            p.actions.container_error = result.err().map_or_else(String::new, |e| e.to_string());
        }
    }

    fn apply_equipment_command(&mut self, player: u32, command: EquipmentCommand) -> Result<()> {
        if matches!(command, EquipmentCommand::SetUnitEnabled { .. }) {
            return self.apply_unit_request(player, command);
        }
        if let EquipmentCommand::ConfigureThermal {
            id,
            revision,
            yaw,
            pitch,
            ref settings,
        } = command
        {
            return self.configure_thermal(player, id, revision, yaw, pitch, settings.clone());
        }
        if let EquipmentCommand::Configure {
            id,
            revision,
            yaw,
            pitch,
            enabled,
            opening,
            pump_reversed,
        } = command
        {
            return self.configure_equipment(
                player,
                id,
                revision,
                yaw,
                pitch,
                enabled,
                opening,
                pump_reversed,
            );
        }
        self.require_external_access(player)?;
        let p = self.players.get(&player).context("玩家尚未连接。")?;
        anyhow::ensure!(
            p.character.hp > 0 && p.actions.open_container.is_none(),
            "当前无法操作设备。"
        );
        anyhow::ensure!(self.tick >= p.actions.edit_after, "操作过快，请稍后重试。");
        let mut bag = p.character.inventory.clone();
        let revision = inventory::next_revision(self.industry.revision())?;
        let mut next_id = self.industry.next_equipment_id();
        let (add, remove) = match command {
            EquipmentCommand::Place {
                target: expected,
                yaw,
                pitch,
                kind,
                axis,
                tank_size,
                column_design,
                inventory_revision,
                slot,
            } => {
                anyhow::ensure!(inventory_revision == bag.revision, "物品栏已变化，请重试。");
                anyhow::ensure!(
                    self.terrain.equipment.len() < MAX_EQUIPMENT,
                    "世界设备数量已达到 {MAX_EQUIPMENT} 台上限。"
                );
                anyhow::ensure!(
                    slot < HOTBAR_SLOTS as u8 && slot == bag.selected,
                    "请选择当前快捷栏设备。"
                );
                let item = bag.slots[slot as usize]
                    .as_mut()
                    .context("当前快捷栏为空。")?;
                anyhow::ensure!(
                    item.item_id == kind.item_id() && item.quantity > 0,
                    "当前物品与设备不符。"
                );
                let feet = p.character.body.position;
                let hit = self
                    .frontier
                    .with_interaction(self.mode, player, feet, |view| {
                        view.target(&self.terrain, feet, yaw, pitch).ok_or_else(|| {
                            self.construction_miss(feet, yaw, pitch, "目标太远或被遮挡。")
                        })
                    })
                    .context("目标太远或被遮挡。")??;
                anyhow::ensure!(
                    hit.position == expected && hit.normal != [0; 3],
                    "目标已变化，请重新瞄准。"
                );
                let origin =
                    placement_origin_configured(hit, kind, tank_size, column_design.as_ref());
                let equipment = Equipment {
                    id: next_id,
                    revision,
                    kind,
                    origin,
                    axis,
                    contents: vec![],
                    internal_energy_j: 0.0,
                    enabled: false,
                    unit_enabled: false,
                    utility: kind.initial_utility(),
                    opening: 1.0,
                    pump_reversed: false,
                    pipe_ends: None,
                    tank_size,
                    column_design,
                    thermal: kind
                        .has_thermal_control()
                        .then(exa_protocol::ThermalSettings::default),
                    reading: None,
                };
                anyhow::ensure!(equipment.valid(), "设备方向或位置无效。");
                next_id = next_id
                    .checked_add(1)
                    .filter(|id| *id <= i64::MAX as u64)
                    .context("设备标识已耗尽。")?;
                let cells = occupied_cells(&equipment);
                anyhow::ensure!(
                    cells.iter().all(|&cell| self.terrain.get(cell) == AIR)
                        && !self.equipment_conflicts(&equipment),
                    "设备占用范围与地形、其他设备或未加载区块冲突。"
                );
                anyhow::ensure!(
                    !self
                        .ground
                        .items()
                        .iter()
                        .any(|item| cells.contains(&item.position.map(|v| v.floor() as i32))),
                    "请先拾取设备占用位置的物品。"
                );
                let boxes = collision_boxes(&equipment);
                let collides = |feet: [f32; 3]| {
                    boxes.iter().any(|b| {
                        let low = [feet[0] - RADIUS, feet[1], feet[2] - RADIUS];
                        let high = [feet[0] + RADIUS, feet[1] + HEIGHT, feet[2] + RADIUS];
                        (0..3).all(|i| low[i] < b.max[i] && high[i] > b.min[i])
                    })
                };
                anyhow::ensure!(
                    !self
                        .players
                        .values()
                        .any(|p| p.character.hp > 0 && collides(p.character.body.position))
                        && !self.npcs.equipment_blocked(&equipment, collides),
                    "不能在角色身体内建造设备。"
                );
                self.check_frontier_device(&equipment, &boxes)?;
                item.quantity -= 1;
                if item.quantity == 0 {
                    bag.slots[slot as usize] = None;
                }
                (Some(equipment), None)
            }
            EquipmentCommand::Remove {
                id,
                revision,
                yaw,
                pitch,
                inventory_revision,
            } => {
                anyhow::ensure!(inventory_revision == bag.revision, "物品栏已变化，请重试。");
                let hit = self
                    .equipment_target(player, p, yaw, pitch)
                    .context("设备太远或被遮挡。")?;
                anyhow::ensure!(hit.equipment == Some(id), "设备目标已变化或被遮挡。");
                let equipment = self.terrain.equipment.get(&id).context("设备已被拆除。")?;
                anyhow::ensure!(equipment.revision == revision, "设备已变化，请重试。");
                anyhow::ensure!(equipment.is_empty(), "设备中仍有物料，不能拆除。");
                anyhow::ensure!(
                    equipment.kind != EquipmentKind::PipeRack
                        || !self
                            .terrain
                            .equipment
                            .at_cell(equipment.origin)
                            .any(|above| above.kind == EquipmentKind::Pipe),
                    "请先拆除管架承托的管道。"
                );
                anyhow::ensure!(
                    insert(
                        self.registry.stack_limit(equipment.kind.item_id()),
                        &mut bag.slots,
                        &InventoryEntry {
                            instance: None,
                            item_id: equipment.kind.item_id().into(),
                            quantity: 1
                        }
                    ) == 1,
                    "物品栏已满，无法收取设备。"
                );
                (None, Some(id))
            }
            EquipmentCommand::Configure { .. }
            | EquipmentCommand::ConfigureThermal { .. }
            | EquipmentCommand::SetUnitEnabled { .. } => {
                unreachable!()
            }
            EquipmentCommand::BeginPipe { .. }
            | EquipmentCommand::LayPipe { .. }
            | EquipmentCommand::CancelPipe { .. }
            | EquipmentCommand::CheckAssembly { .. }
            | EquipmentCommand::Utility(_) => unreachable!(),
        };
        bag.revision = inventory::next_revision(bag.revision)?;
        self.industry.commit_equipment_set(
            &mut self.terrain.equipment,
            add,
            remove,
            revision,
            next_id,
        )?;
        let p = self.players.get_mut(&player).unwrap();
        p.character.inventory = bag;
        p.actions.edit_after = self.tick + 6;
        p.construction(self.tick);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn configure_equipment(
        &mut self,
        player: u32,
        id: u64,
        expected: u64,
        yaw: f32,
        pitch: f32,
        enabled: bool,
        opening: f64,
        pump_reversed: bool,
    ) -> Result<()> {
        self.require_external_access(player)?;
        let p = self.players.get(&player).context("玩家尚未连接。")?;
        anyhow::ensure!(
            p.character.hp > 0
                && p.actions.open_container.is_none()
                && self.tick >= p.actions.edit_after,
            "当前无法操作设备。"
        );
        anyhow::ensure!(
            self.equipment_target(player, p, yaw, pitch)
                .is_some_and(|hit| hit.equipment == Some(id)),
            "设备太远或被遮挡。"
        );
        let old = self.terrain.equipment.get(&id).context("设备不存在。")?;
        anyhow::ensure!(old.revision == expected, "设备已变化，请重试。");
        anyhow::ensure!(
            matches!(old.kind, EquipmentKind::Pump | EquipmentKind::Valve),
            "此设备没有可调控制。"
        );
        let mut changed = old.clone();
        changed.enabled = enabled;
        changed.opening = opening;
        changed.pump_reversed = pump_reversed;
        changed.reading = None;
        anyhow::ensure!(changed.valid(), "无效设备设置。");
        let revision = inventory::next_revision(self.industry.revision())?;
        changed.revision = revision;
        self.industry
            .commit_device_ledger(&mut self.terrain.equipment, changed, revision, None)?;
        self.players.get_mut(&player).unwrap().actions.edit_after = self.tick + 6;
        Ok(())
    }

    fn apply_unit_request(&mut self, player: u32, command: EquipmentCommand) -> Result<()> {
        let EquipmentCommand::SetUnitEnabled {
            request_id,
            id,
            revision,
            yaw,
            pitch,
            enabled,
        } = command
        else {
            anyhow::bail!("无效单元控制请求。");
        };
        anyhow::ensure!(
            request_id > 0 && request_id <= i64::MAX as u64,
            "无效单元请求编号。"
        );
        let p = self.players.get(&player).context("玩家尚未连接。")?;
        if let Some((previous, error)) = &p.connection.unit_request {
            let EquipmentCommand::SetUnitEnabled {
                request_id: old_request,
                ..
            } = previous
            else {
                unreachable!("unit request cache only stores unit commands");
            };
            if request_id == *old_request {
                anyhow::ensure!(*previous == command, "单元请求编号重复且内容不同。");
                return match error {
                    Some(error) => Err(anyhow::anyhow!(error.clone())),
                    None => Ok(()),
                };
            }
            anyhow::ensure!(request_id > *old_request, "单元控制请求已过期。");
        }
        let result = (|| {
            self.require_external_access(player)?;
            let p = self.players.get(&player).context("玩家尚未连接。")?;
            anyhow::ensure!(
                p.character.hp > 0
                    && p.actions.open_container.is_none()
                    && self.tick >= p.actions.edit_after,
                "当前无法操作设备。"
            );
            anyhow::ensure!(yaw.is_finite() && pitch.is_finite(), "无效视线参数。");
            anyhow::ensure!(
                self.equipment_target(player, p, yaw, pitch)
                    .is_some_and(|hit| hit.equipment == Some(id)),
                "设备太远或被遮挡。"
            );
            let old = self.terrain.equipment.get(&id).context("设备不存在。")?;
            anyhow::ensure!(old.revision == revision, "设备已变化，请重试。");
            anyhow::ensure!(old.kind.is_process_unit(), "此设备没有单元运行控制。");
            let next = inventory::next_revision(self.industry.revision())?;
            let mut changed = old.clone();
            changed.unit_enabled = enabled;
            changed.revision = next;
            changed.reading = None;
            anyhow::ensure!(changed.valid(), "无效设备事实。");
            self.industry
                .commit_device_ledger(&mut self.terrain.equipment, changed, next, None)?;
            self.players.get_mut(&player).unwrap().actions.edit_after = self.tick + 6;
            Ok(())
        })();
        let error = result.as_ref().err().map(ToString::to_string);
        self.players
            .get_mut(&player)
            .unwrap()
            .connection
            .unit_request = Some((command, error));
        result
    }

    pub fn industry_ledger(&self) -> &crate::industry_data::ExchangeLedger {
        self.industry.ledger_ref()
    }

    #[allow(clippy::too_many_arguments)]
    fn configure_thermal(
        &mut self,
        player: u32,
        id: u64,
        expected: u64,
        yaw: f32,
        pitch: f32,
        settings: exa_protocol::ThermalSettings,
    ) -> Result<()> {
        self.require_external_access(player)?;
        let p = self.players.get(&player).context("玩家尚未连接。")?;
        anyhow::ensure!(
            p.character.hp > 0
                && p.actions.open_container.is_none()
                && self.tick >= p.actions.edit_after,
            "当前无法操作设备。"
        );
        anyhow::ensure!(
            self.equipment_target(player, p, yaw, pitch)
                .is_some_and(|hit| hit.equipment == Some(id)),
            "设备太远或被遮挡。"
        );
        let old = self.terrain.equipment.get(&id).context("设备不存在。")?;
        anyhow::ensure!(old.revision == expected, "设备已变化，请重试。");
        anyhow::ensure!(
            old.kind.has_thermal_control() && settings.valid(),
            "无效换热设置。"
        );
        let revision = inventory::next_revision(self.industry.revision())?;
        let mut changed = old.clone();
        changed.thermal = Some(settings);
        changed.reading = None;
        changed.revision = revision;
        self.industry
            .commit_device_ledger(&mut self.terrain.equipment, changed, revision, None)?;
        self.players.get_mut(&player).unwrap().actions.edit_after = self.tick + 6;
        Ok(())
    }

    pub(super) fn exchange_thermal(
        &mut self,
        player: u32,
        id: u64,
        charge: Option<([f64; 2], f64)>,
        heat: Option<f64>,
    ) -> Result<()> {
        let p = self.players.get(&player).context("玩家尚未连接。")?;
        anyhow::ensure!(
            p.character.hp > 0 && p.actions.open_container.is_none(),
            "当前无法操作设备。"
        );
        anyhow::ensure!(
            self.equipment_target(player, p, p.character.yaw, p.character.pitch)
                .is_some_and(|hit| hit.equipment == Some(id)),
            "请在近处瞄准密闭容器。"
        );
        let mut changed = self
            .terrain
            .equipment
            .get(&id)
            .context("设备不存在。")?
            .clone();
        anyhow::ensure!(
            matches!(
                changed.kind,
                EquipmentKind::Vessel | EquipmentKind::Reboiler
            ),
            "此指令需要密闭罐或再沸器。"
        );
        let mut ledger = self.industry.ledger();
        if let Some((amounts, t)) = charge {
            let energy =
                crate::process::charge(&mut changed, amounts, t).map_err(anyhow::Error::msg)?;
            for (total, n) in ledger.hydro_injected_moles.iter_mut().zip(amounts) {
                *total += n;
            }
            ledger.hydro_injected_energy_j += energy;
        } else if let Some(j) = heat {
            crate::process::heat(&mut changed, j).map_err(anyhow::Error::msg)?;
            if j >= 0.0 {
                ledger.heat_added_j += j;
            } else {
                ledger.heat_removed_j -= j;
            }
        } else {
            let amounts = crate::thermo::amounts_from_materials(&changed.contents)
                .map_err(anyhow::Error::msg)?;
            for (total, n) in ledger.hydro_drained_moles.iter_mut().zip(amounts) {
                *total += n;
            }
            ledger.hydro_drained_energy_j += crate::process::stored_energy_j(&changed);
            changed.contents.clear();
            changed.internal_energy_j = 0.0;
        }
        anyhow::ensure!(
            ledger.valid() && changed.valid(),
            "物料或能量交换超出范围。"
        );
        let revision = inventory::next_revision(self.industry.revision())?;
        changed.revision = revision;
        changed.reading = None;
        self.industry.commit_device_ledger(
            &mut self.terrain.equipment,
            changed,
            revision,
            Some(ledger),
        )?;
        Ok(())
    }

    pub(super) fn exchange_water(
        &mut self,
        player: u32,
        id: u64,
        fill: Option<(f64, f64)>,
    ) -> Result<()> {
        if fill.is_none()
            && self
                .terrain
                .equipment
                .get(&id)
                .is_some_and(|e| matches!(e.kind, EquipmentKind::Vessel | EquipmentKind::Reboiler))
        {
            return self.exchange_thermal(player, id, None, None);
        }
        let p = self.players.get(&player).context("玩家尚未连接。")?;
        anyhow::ensure!(
            p.character.hp > 0 && p.actions.open_container.is_none(),
            "当前无法操作设备。"
        );
        anyhow::ensure!(
            self.equipment_target(player, p, p.character.yaw, p.character.pitch)
                .is_some_and(|hit| hit.equipment == Some(id)),
            "请在近处瞄准要注排的储罐。"
        );
        let mut changed = self
            .terrain
            .equipment
            .get(&id)
            .context("设备不存在。")?
            .clone();
        let mut ledger = self.industry.ledger();
        if let Some((liters, temperature)) = fill {
            let (moles, energy) = crate::process::fill_water(&mut changed, liters, temperature)
                .map_err(anyhow::Error::msg)?;
            ledger.injected_moles += moles;
            ledger.injected_energy_j += energy;
        } else {
            let (moles, energy) =
                crate::process::drain_water(&mut changed).map_err(anyhow::Error::msg)?;
            ledger.drained_moles += moles;
            ledger.drained_energy_j += energy;
        }
        anyhow::ensure!(ledger.valid() && changed.valid(), "注排结果超出有效范围。");
        let revision = inventory::next_revision(self.industry.revision())?;
        changed.revision = revision;
        changed.reading = None;
        self.industry.commit_device_ledger(
            &mut self.terrain.equipment,
            changed,
            revision,
            Some(ledger),
        )?;
        Ok(())
    }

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
    pub(super) fn commit_group(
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
    pub(super) fn commit_flow(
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

    pub(super) fn pause_group(&mut self, ids: &[u64], error: &str) -> bool {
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

    pub(super) fn equipment_occupies(&self, cell: [i32; 3]) -> bool {
        self.terrain.equipment.at_cell(cell).next().is_some()
    }
    pub(super) fn equipment_conflicts(&self, proposed: &Equipment) -> bool {
        self.terrain.equipment.conflicts(proposed)
    }

    pub(super) fn broadcast_equipment(&mut self) {
        self.broadcast_assembly_reports();
        self.expire_pipe_starts();
        let mut slow = Vec::new();
        for (&id, p) in &mut self.players {
            if p.view.industry_revision == Some(self.industry.revision())
                && p.view.industry_columns == p.view.sent_columns
            {
                continue;
            }
            let visible = self
                .terrain
                .equipment
                .in_columns(p.view.sent_columns.iter().copied());
            // A remote group's step must not resend a stationary factory.
            // A changed subscription still requires a full replacement.
            let devices: Vec<_> = visible.collect();
            if p.view.industry_columns == p.view.sent_columns
                && devices.iter().copied().eq(&p.view.visible_devices)
            {
                p.view.industry_revision = Some(self.industry.revision());
                continue;
            }
            let visible_devices: Vec<_> = devices.into_iter().cloned().collect();
            if let Err(error) = p.connection.queue_required(ServerMessage::EquipmentState {
                revision: self.industry.revision(),
                devices: visible_devices
                    .iter()
                    .cloned()
                    .map(EquipmentSnapshot::from)
                    .collect(),
            }) {
                slow.push((id, error));
            } else {
                p.view.visible_devices = visible_devices;
                p.view.industry_revision = Some(self.industry.revision());
                p.view.industry_columns.clone_from(&p.view.sent_columns);
            }
        }
        for (id, error) in slow {
            self.delivery_failed(id, error);
        }
    }

    // The monolithic v14 test world always references industrial v7.
    #[cfg(test)]
    pub(super) fn write_industry_checkpoint(&self, path: &Path, generation: &str) -> Result<()> {
        let archive = crate::industry_data::IndustryArchive::capture(
            &self.terrain,
            self.world_seed,
            self.tick,
            generation.into(),
            self.industry.revision(),
            self.industry.next_equipment_id(),
            self.industry.ledger(),
        )?;
        let folder = path.with_extension("industry");
        std::fs::create_dir_all(&folder)?;
        crate::industry_data::write_v7_fixture(&folder.join(format!("{generation}.rkyv")), archive)
    }

    pub(super) fn load_industry_checkpoint(
        &mut self,
        path: &Path,
        generation: &str,
        version: u32,
    ) -> Result<()> {
        let archive_path = path
            .with_extension("industry")
            .join(format!("{generation}.rkyv"));
        use crate::industry_data;
        let archive = match version {
            8 => industry_data::read_legacy(&archive_path)?,
            9 => industry_data::read_v2(&archive_path)?,
            10 => industry_data::read_v3(&archive_path)?,
            11 => industry_data::read_v4(&archive_path)?,
            12 => industry_data::read_v5(&archive_path)?,
            13 => industry_data::read_v6(&archive_path)?,
            14..=27 => industry_data::read_v7(&archive_path)?,
            28 | 29 => industry_data::read(&archive_path)?,
            _ => anyhow::bail!("unsupported world version for industry archive"),
        };
        anyhow::ensure!(
            archive.generation == generation
                && archive.seed == self.world_seed
                && archive.last_update == self.tick,
            "industry checkpoint identity mismatch"
        );
        let equipment = archive.restore(&self.terrain)?;
        self.terrain.equipment.replace(equipment);
        self.industry
            .restore_archive(archive.revision, archive.next_id, archive.ledger);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    mod thermal_pair;
    use super::*;

    fn world() -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
        sandbox([1; 16])
    }

    fn sandbox(uuid: [u8; 16]) -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
        let mut grid = Grid::unknown();
        for x in -1..=1 {
            for z in -1..=1 {
                for y in (0..WORLD_HEIGHT).step_by(16) {
                    grid.apply_chunk([x * 16, y, z * 16], &vec![AIR; 4096]);
                }
                for dx in 0..16 {
                    for dz in 0..16 {
                        grid.set([x * 16 + dx, 80, z * 16 + dz], STONE);
                    }
                }
            }
        }
        let mut world = VoxelWorld::with_map(7, grid).unwrap();
        world.npcs.clear();
        world.ground.items_for_test_mut().clear();
        let (tx, rx) = mpsc::channel(256);
        world
            .register_profile(1, uuid, "builder".into(), tx)
            .unwrap();
        world.players.get_mut(&1).unwrap().character.body.position = [-0.5, 81.0, 18.5];
        world.industry_kit(1).unwrap();
        (world, rx)
    }

    fn aim(w: &VoxelWorld, point: [f32; 3]) -> (f32, f32) {
        let p = w.players[&1].character.body.position;
        let d = [
            point[0] - p[0],
            point[1] - p[1] - exa_simulation::EYE_HEIGHT,
            point[2] - p[2],
        ];
        (
            d[0].atan2(-d[2]),
            d[1].atan2((d[0] * d[0] + d[2] * d[2]).sqrt()),
        )
    }
    fn place_tank(w: &mut VoxelWorld) {
        let (yaw, pitch) = aim(w, [-0.5, 81.0, 15.5]);
        w.apply_equipment_command(
            1,
            EquipmentCommand::Place {
                target: [-1, 80, 15],
                yaw,
                pitch,
                kind: EquipmentKind::Tank,
                axis: 0,
                tank_size: None,
                column_design: None,
                inventory_revision: w.players[&1].character.inventory.revision,
                slot: 0,
            },
        )
        .unwrap();
    }

    #[test]
    fn npc_blocks_tank_across_column_boundary() {
        let (mut w, _rx) = world();
        let (yaw, pitch) = aim(&w, [-0.5, 81., 15.5]);
        let original = w.players[&1].character.inventory.clone();
        w.spawn_test_npc(1, [-0.5, 81., 15.5]);
        let err = w
            .apply_equipment_command(
                1,
                EquipmentCommand::Place {
                    target: [-1, 80, 15],
                    yaw,
                    pitch,
                    kind: EquipmentKind::Tank,
                    axis: 0,
                    tank_size: None,
                    column_design: None,
                    inventory_revision: original.revision,
                    slot: 0,
                },
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("角色身体"),
            "Missing tank obstruction warning"
        );
        assert_eq!(w.players[&1].character.inventory, original);
        assert!(w.terrain.equipment.is_empty());
    }

    #[test]
    fn unit_control_is_authoritative_replay_safe_and_independent_of_reading_revision() {
        let (mut w, _rx) = world();
        let d = crate::assembly::tests::device(1, EquipmentKind::Reboiler, [0, 81, 15]);
        w.terrain.equipment.insert(1, d);
        *w.industry.next_equipment_id_for_test_mut() = 2;
        w.players.get_mut(&1).unwrap().character.body.position = [1.5, 81.0, 19.0];
        let (yaw, pitch) = aim(&w, [1.5, 82.0, 17.5]);
        let command = |request_id, revision, enabled| EquipmentCommand::SetUnitEnabled {
            request_id,
            id: 1,
            revision,
            yaw,
            pitch,
            enabled,
        };
        let first = command(1, 0, true);
        w.apply_equipment_command(1, first.clone()).unwrap();
        let revision = w.industry.revision();
        assert!(w.terrain.equipment[&1].unit_enabled);
        w.apply_equipment_command(1, first).unwrap();
        assert_eq!(w.industry.revision(), revision);
        assert!(w.apply_equipment_command(1, command(1, 0, false)).is_err());
        assert!(w.terrain.equipment[&1].unit_enabled);
        // A worker may publish new observations without invalidating a control handle.
        assert!(w.apply_industry_result(revision, Err("test observation".into())));
        assert!(w.industry.revision() > revision);
        assert_eq!(w.terrain.equipment[&1].revision, revision);
        w.tick += 6;
        w.apply_equipment_command(1, command(2, revision, false))
            .unwrap();
        assert!(!w.terrain.equipment[&1].unit_enabled);
        let stopped = w.terrain.equipment[&1].clone();
        assert!(w
            .apply_equipment_command(1, command(1, revision, true))
            .is_err());
        w.tick += 6;
        assert!(w
            .apply_equipment_command(1, command(3, revision, true))
            .is_err());
        assert_eq!(w.terrain.equipment[&1], stopped);
        w.players.get_mut(&1).unwrap().character.body.position = [15.0, 81.0, 19.0];
        assert!(w
            .apply_equipment_command(1, command(4, stopped.revision, true))
            .is_err());
        assert_eq!(w.terrain.equipment[&1], stopped);
        let mut changed = stopped.clone();
        changed.unit_enabled = true;
        assert!(w.apply_industry_result(
            w.industry.revision(),
            Ok(crate::process::FlowStep {
                devices: vec![changed],
                pump_work_j: 0.0,
            })
        ));
        assert!(!w.terrain.equipment[&1].unit_enabled);
    }

    #[test]
    fn version_thirteen_migration_preserves_facts_backs_up_and_requires_unit_opt_in() {
        let (mut w, _) = world();
        for (id, kind, x) in [
            (1, EquipmentKind::Reboiler, 0),
            (2, EquipmentKind::Condenser, 5),
            (3, EquipmentKind::Tee, 10),
            (4, EquipmentKind::Vessel, 13),
        ] {
            w.terrain
                .equipment
                .insert(id, crate::assembly::tests::device(id, kind, [x, 81, 15]));
        }
        let legacy = w.terrain.equipment.get_mut(&1).unwrap();
        legacy.enabled = true;
        legacy.opening = 0.42;
        legacy.pump_reversed = true;
        let energy = crate::process::charge(
            w.terrain.equipment.get_mut(&4).unwrap(),
            [1000.0, 1000.0],
            320.0,
        )
        .unwrap();
        w.industry.ledger_for_test_mut().hydro_injected_moles = [1000.0, 1000.0];
        w.industry.ledger_for_test_mut().hydro_injected_energy_j = energy;
        *w.industry.next_equipment_id_for_test_mut() = 5;
        let expected = w.terrain.equipment.clone();
        let ledger = w.industry.ledger();
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save_v14_fixture(&path).unwrap();
        let mut saved: Save = rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        let ip = path
            .with_extension("industry")
            .join(format!("{}.rkyv", saved.industry_archive.as_ref().unwrap()));
        let archive = crate::industry_data::read_v7(&ip).unwrap();
        std::fs::remove_file(&ip).unwrap();
        crate::industry_data::write_v6_fixture(&ip, &archive).unwrap();
        saved.version = 13;
        let mut bytes = b"DNG3D001".to_vec();
        bytes.extend(saved.pre_calendar_fixture());
        std::fs::write(&path, &bytes).unwrap();
        let mut restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain.equipment, expected);
        assert_eq!(restored.industry.ledger(), ledger);
        assert_eq!(restored.industry.next_equipment_id(), 5);
        assert_eq!(
            std::fs::read(path.with_extension("v13.bak")).unwrap(),
            bytes
        );
        for extension in ["chunks", "players", "entities", "industry"] {
            let backup = dir.path().join(format!("world3d.v13.bak.{extension}"));
            for file in std::fs::read_dir(path.with_extension(extension)).unwrap() {
                let file = file.unwrap();
                assert_eq!(
                    std::fs::read(file.path()).unwrap(),
                    std::fs::read(backup.join(file.file_name())).unwrap()
                );
            }
        }
        let reboiler = restored.terrain.equipment.get_mut(&1).unwrap();
        reboiler.unit_enabled = true;
        reboiler.thermal.as_mut().unwrap().mode = exa_protocol::HeatControlMode::Manual;
        let energy = crate::process::charge(reboiler, [2000.0, 2000.0], 330.0).unwrap();
        restored.industry.ledger_for_test_mut().hydro_injected_moles = [3000.0, 3000.0];
        restored
            .industry
            .ledger_for_test_mut()
            .hydro_injected_energy_j += energy;
        let final_ledger = restored.industry.ledger();
        let final_equipment = restored.terrain.equipment.clone();
        restored.save(&path).unwrap();
        let current: Save = rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        assert_eq!(current.version, regions::WORLD_VERSION);
        let reloaded = VoxelWorld::load(&path).unwrap();
        assert_eq!(reloaded.terrain.equipment, final_equipment);
        assert_eq!(reloaded.industry.ledger(), final_ledger);
        let current_ip = path
            .with_extension("industry")
            .join(format!("{}.rkyv", current.industry_archive.unwrap()));
        assert!(crate::industry_data::read_v6(&current_ip).is_err());
        assert_eq!(
            crate::industry_data::read(&current_ip)
                .unwrap()
                .data_version,
            8
        );
    }

    #[test]
    fn invalid_version_six_unit_facts_are_rejected_before_backup() {
        let (mut w, _) = world();
        w.terrain.equipment.insert(
            1,
            crate::assembly::tests::device(1, EquipmentKind::Reboiler, [0, 81, 15]),
        );
        *w.industry.next_equipment_id_for_test_mut() = 2;
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save_v14_fixture(&path).unwrap();
        let mut saved: Save = rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        saved.version = 13;
        let ip = path
            .with_extension("industry")
            .join(format!("{}.rkyv", saved.industry_archive.as_ref().unwrap()));
        let archive = crate::industry_data::read_v7(&ip).unwrap();
        let mut bytes = b"DNG3D001".to_vec();
        bytes.extend(saved.pre_calendar_fixture());
        std::fs::write(&path, &bytes).unwrap();
        for case in 0..3 {
            let mut invalid = archive.clone();
            match case {
                0 => invalid.equipment[0].internal_energy_j = 1.0,
                1 => {
                    invalid.equipment[0].kind = "game:tee".into();
                    invalid.equipment[0].thermal = None;
                    invalid.equipment[0]
                        .contents
                        .push(crate::industry_data::Component {
                            material: "icheme:water".into(),
                            moles: 1.0,
                        });
                }
                _ => invalid.equipment[0].kind = "unknown:unit".into(),
            }
            std::fs::remove_file(&ip).unwrap();
            crate::industry_data::write_v6_fixture(&ip, &invalid).unwrap();
            let industry_bytes = std::fs::read(&ip).unwrap();
            assert!(VoxelWorld::load(&path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            assert_eq!(std::fs::read(&ip).unwrap(), industry_bytes);
            assert!(!path.with_extension("v13.bak").exists());
        }
    }

    #[test]
    fn reboiler_test_supply_tracks_energy_and_protects_nonempty_equipment() {
        let (mut w, _) = world();
        w.terrain.equipment.insert(
            1,
            crate::assembly::tests::device(1, EquipmentKind::Reboiler, [0, 81, 15]),
        );
        *w.industry.next_equipment_id_for_test_mut() = 2;
        w.players.get_mut(&1).unwrap().character.body.position = [1.5, 81.0, 19.0];
        let (yaw, pitch) = aim(&w, [1.5, 82.0, 17.5]);
        let p = w.players.get_mut(&1).unwrap();
        p.character.yaw = yaw;
        p.character.pitch = pitch;
        w.exchange_thermal(1, 1, Some(([2000.0, 2000.0], 330.0)), None)
            .unwrap();
        let charged = w.terrain.equipment[&1].clone();
        let energy = crate::process::stored_energy_j(&charged);
        assert_eq!(w.industry.ledger().hydro_injected_moles, [2000.0, 2000.0]);
        assert_eq!(w.industry.ledger().hydro_injected_energy_j, energy);
        assert!(w.apply_equipment_command(1, remove(&w, 1)).is_err());
        assert_eq!(w.terrain.equipment[&1], charged);
        assert!(w.exchange_water(1, 1, Some((10.0, 300.0))).is_err());
        assert_eq!(w.terrain.equipment[&1], charged);
        w.exchange_thermal(1, 1, None, Some(1000.0)).unwrap();
        assert_eq!(w.industry.ledger().heat_added_j, 1000.0);
        w.exchange_water(1, 1, None).unwrap();
        assert!(w.terrain.equipment[&1].is_empty());
        assert_eq!(w.terrain.equipment[&1].internal_energy_j, 0.0);
        assert_eq!(w.industry.ledger().hydro_drained_moles, [2000.0, 2000.0]);
        assert!((w.industry.ledger().hydro_drained_energy_j - energy - 1000.0).abs() < 1e-6);
        w.apply_equipment_command(1, remove(&w, 1)).unwrap();
        assert!(w.terrain.equipment.is_empty());
    }
    #[test]
    fn sized_tank_build_is_atomic_costs_one_and_round_trips() {
        let (mut w, _rx) = world();
        w.players.get_mut(&1).unwrap().character.body.position = [-0.5, 81.0, 13.0];
        let (yaw, pitch) = aim(&w, [-0.5, 81.0, 15.5]);
        let bag = w.players[&1].character.inventory.clone();
        let command = |size| EquipmentCommand::Place {
            target: [-1, 80, 15],
            yaw,
            pitch,
            kind: EquipmentKind::Tank,
            axis: 0,
            tank_size: Some(size),
            column_design: None,
            inventory_revision: bag.revision,
            slot: 0,
        };
        let size = exa_protocol::TankSize {
            diameter: 6,
            height: 12,
        };
        assert!(w
            .apply_equipment_command(
                1,
                command(exa_protocol::TankSize {
                    diameter: 7,
                    height: 12
                })
            )
            .is_err());
        // Obstruction is in the expanded footprint, beyond the old 2x3x2 tank.
        w.terrain.set([4, 91, 20], STONE);
        assert!(w.apply_equipment_command(1, command(size)).is_err());
        assert_eq!(w.players[&1].character.inventory, bag);
        assert_eq!(w.industry.next_equipment_id(), 1);
        assert!(w.terrain.equipment.is_empty());
        w.terrain.set([4, 91, 20], AIR);
        w.apply_equipment_command(1, command(size)).unwrap();
        assert_eq!(w.terrain.equipment[&1].tank_size, Some(size));
        assert_eq!(
            w.players[&1].character.inventory.slots[0]
                .as_ref()
                .unwrap()
                .quantity,
            1
        );
        crate::process::fill_water(w.terrain.equipment.get_mut(&1).unwrap(), 20_000.0, 300.0)
            .unwrap();
        let before = w.terrain.equipment.clone();
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save(&path).unwrap();
        assert_eq!(VoxelWorld::load(&path).unwrap().terrain.equipment, before);
        let (revision, mut ds) = w.industry_input().unwrap();
        ds[0].tank_size = Some(exa_protocol::TankSize {
            diameter: 5,
            height: 12,
        });
        assert!(w.apply_industry_result(
            revision,
            Ok(crate::process::FlowStep {
                devices: ds,
                pump_work_j: 0.0
            })
        ));
        assert_eq!(w.terrain.equipment[&1].tank_size, Some(size));
        assert_eq!(w.terrain.equipment[&1].contents, before[&1].contents);
        assert_eq!(
            w.terrain.equipment[&1].internal_energy_j,
            before[&1].internal_energy_j
        );
    }
    fn remove(w: &VoxelWorld, id: u64) -> EquipmentCommand {
        let e = &w.terrain.equipment[&id];
        let point = [
            e.origin[0] as f32 + 1.0,
            e.origin[1] as f32 + 1.4,
            e.origin[2] as f32 + 1.0,
        ];
        let (yaw, pitch) = aim(w, point);
        EquipmentCommand::Remove {
            id,
            revision: e.revision,
            yaw,
            pitch,
            inventory_revision: w.players[&1].character.inventory.revision,
        }
    }
    fn directory() -> tempfile::TempDir {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/industry-tests");
        std::fs::create_dir_all(&root).unwrap();
        tempfile::tempdir_in(root).unwrap()
    }

    #[test]
    fn old_nonwater_inventory_survives_migration_pause_and_save() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        let tank = w.terrain.equipment.get_mut(&1).unwrap();
        tank.contents.push(MaterialAmount {
            material: "legacy:oil".into(),
            moles: 42.0,
        });
        tank.internal_energy_j = 12345.0;
        let original = tank.clone();
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save_v14_fixture(&path).unwrap();
        let mut manifest: Save =
            rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        manifest.version = 8;
        let ip = path.with_extension("industry").join(format!(
            "{}.rkyv",
            manifest.industry_archive.as_ref().unwrap()
        ));
        let archive = crate::industry_data::read_v7(&ip).unwrap();
        std::fs::remove_file(&ip).unwrap();
        crate::industry_data::write_legacy_fixture(&ip, &archive).unwrap();
        let mut old = b"DNG3D001".to_vec();
        old.extend(manifest.pre_calendar_fixture());
        std::fs::write(&path, &old).unwrap();
        let mut restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain.equipment[&1], original);
        assert_eq!(std::fs::read(path.with_extension("v8.bak")).unwrap(), old);
        let backup = dir
            .path()
            .join("world3d.v8.bak.industry")
            .join(ip.file_name().unwrap());
        assert_eq!(std::fs::read(backup).unwrap(), std::fs::read(&ip).unwrap());
        let (revision, input) = restored.industry_input().unwrap();
        restored.apply_industry_result(revision, crate::process::solve(&input, 0.2));
        let tank = &restored.terrain.equipment[&1];
        assert_eq!(tank.contents, original.contents);
        assert_eq!(tank.internal_energy_j, original.internal_energy_j);
        assert!(
            tank.reading.as_ref().unwrap().status.contains("暂停"),
            "Migrated tank did not report paused state"
        );
        restored.save(&path).unwrap();
        assert_eq!(
            VoxelWorld::load(&path).unwrap().terrain.equipment[&1],
            original
        );
    }

    #[test]
    fn version_nine_migrates_exact_water_facts_and_ledger_with_complete_backup() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        crate::process::fill_water(w.terrain.equipment.get_mut(&1).unwrap(), 2345.0, 303.15)
            .unwrap();
        w.industry.ledger_for_test_mut().injected_moles = 456.0;
        w.industry.ledger_for_test_mut().pump_work_j = 123.0;
        let expected = w.terrain.equipment.clone();
        let ledger = w.industry.ledger();
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save_v14_fixture(&path).unwrap();
        let mut manifest: Save =
            rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        manifest.version = 9;
        let ip = path.with_extension("industry").join(format!(
            "{}.rkyv",
            manifest.industry_archive.as_ref().unwrap()
        ));
        let archive = crate::industry_data::read_v7(&ip).unwrap();
        std::fs::remove_file(&ip).unwrap();
        crate::industry_data::write_v2_fixture(&ip, &archive).unwrap();
        let old_archive = std::fs::read(&ip).unwrap();
        let mut old = b"DNG3D001".to_vec();
        old.extend(manifest.pre_calendar_fixture());
        std::fs::write(&path, &old).unwrap();
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain.equipment, expected);
        assert_eq!(restored.industry.ledger(), ledger);
        assert_eq!(std::fs::read(path.with_extension("v9.bak")).unwrap(), old);
        assert_eq!(
            std::fs::read(
                dir.path()
                    .join("world3d.v9.bak.industry")
                    .join(ip.file_name().unwrap())
            )
            .unwrap(),
            old_archive
        );
        restored.save(&path).unwrap();
        let current: Save = rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        assert_eq!(current.version, regions::WORLD_VERSION);
        assert_eq!(VoxelWorld::load(&path).unwrap().terrain.equipment, expected);
    }

    #[test]
    fn reflux_foundation_roundtrips_existing_archive_layout_and_preserves_old_columns() {
        let (mut world, _rx) = world();
        world
            .terrain
            .equipment
            .replace(crate::assembly::reflux_fixture([0, 81, 0]));
        let mut legacy = world.terrain.equipment[&1].clone();
        legacy.id = 90;
        legacy.kind = EquipmentKind::Column;
        legacy.origin = [-10, 81, 8];
        world.terrain.equipment.insert(90, legacy.clone());
        *world.industry.next_equipment_id_for_test_mut() =
            world.terrain.equipment.keys().max().unwrap() + 1;
        crate::process::charge(
            world.terrain.equipment.get_mut(&2).unwrap(),
            [1000.0, 500.0],
            320.0,
        )
        .unwrap();
        world.industry.ledger_for_test_mut().heat_added_j = 123.0;
        world.industry.ledger_for_test_mut().pump_work_j = 45.0;
        let expected = world.terrain.equipment.clone();
        let ledger = world.industry.ledger();
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        world.save(&path).unwrap();
        let before = std::fs::read(&path).unwrap();
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain.equipment, expected);
        assert_eq!(restored.industry.ledger(), ledger);
        assert_eq!(
            exa_simulation::equipment::ports(&restored.terrain.equipment[&90]).len(),
            3
        );
        assert_eq!(
            crate::assembly::inspect(&restored.terrain.equipment, 1, 1).status,
            exa_protocol::AssemblyStatus::Complete
        );
        let manifest: Save = rmp_serde::from_slice(&before[8..]).unwrap();
        assert_eq!(manifest.version, regions::WORLD_VERSION);
        let archive_path = path
            .with_extension("industry")
            .join(format!("{}.rkyv", manifest.industry_archive.unwrap()));
        let mut archive = crate::industry_data::read(&archive_path).unwrap();
        assert_eq!(archive.data_version, 8);
        archive
            .equipment
            .iter_mut()
            .find(|d| d.id == 3)
            .unwrap()
            .kind = "game:future_condenser".into();
        std::fs::remove_file(&archive_path).unwrap();
        crate::industry_data::write_new(&archive_path, &archive).unwrap();
        let malformed = std::fs::read(&archive_path).unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(std::fs::read(&archive_path).unwrap(), malformed);
    }

    #[test]
    fn sealed_exchange_rejects_stale_worker_and_persists_signed_energy_ledger() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        w.terrain.equipment.get_mut(&1).unwrap().kind = EquipmentKind::Vessel;
        let (yaw, pitch) = aim(&w, [0.0, 82.4, 16.0]);
        let p = w.players.get_mut(&1).unwrap();
        p.character.yaw = yaw;
        p.character.pitch = pitch;
        w.exchange_thermal(1, 1, Some(([1000.0, 1000.0], 320.0)), None)
            .unwrap();
        assert_eq!(w.industry.ledger().hydro_injected_moles, [1000.0, 1000.0]);
        let (revision, input) = w.industry_input().unwrap();
        let before = w.terrain.equipment[&1].clone();
        let ledger = w.industry.ledger();
        assert!(w
            .exchange_thermal(1, 1, Some(([1.0, 1.0], 320.0)), None)
            .is_err());
        assert!(w.exchange_thermal(1, 1, None, Some(1e15)).is_err());
        assert_eq!(w.terrain.equipment[&1], before);
        assert_eq!(w.industry.ledger(), ledger);
        w.exchange_thermal(1, 1, None, Some(1000.0)).unwrap();
        assert!(!w.apply_industry_result(revision, crate::process::solve(&input, 0.2)));
        assert_eq!(w.industry.ledger().heat_added_j, 1000.0);
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save(&path).unwrap();
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.industry.ledger(), w.industry.ledger());
        assert_eq!(restored.terrain.equipment, w.terrain.equipment);
        w.exchange_water(1, 1, None).unwrap();
        assert!(w.terrain.equipment[&1].is_empty());
        let ledger = w.industry.ledger();
        assert_eq!(ledger.hydro_injected_moles, ledger.hydro_drained_moles);
        assert!(
            (ledger.hydro_injected_energy_j + ledger.heat_added_j - ledger.hydro_drained_energy_j)
                .abs()
                < 1e-7
        );
    }

    #[test]
    fn version_ten_migration_preserves_thermal_facts_and_all_archive_backups() {
        let (mut w, _) = world();
        place_tank(&mut w);
        crate::process::fill_water(w.terrain.equipment.get_mut(&1).unwrap(), 2000.0, 300.0)
            .unwrap();
        let mut vessel = w.terrain.equipment[&1].clone();
        vessel.id = 2;
        vessel.origin = [4, 81, 15];
        vessel.kind = EquipmentKind::Vessel;
        vessel.contents.clear();
        vessel.internal_energy_j = 0.0;
        let energy = crate::process::charge(&mut vessel, [1000.0, 1000.0], 320.0).unwrap();
        w.terrain.equipment.insert(2, vessel);
        *w.industry.next_equipment_id_for_test_mut() = 3;
        w.industry.ledger_for_test_mut().hydro_injected_moles = [1000.0, 1000.0];
        w.industry.ledger_for_test_mut().hydro_injected_energy_j = energy;
        w.industry.ledger_for_test_mut().heat_added_j = 123.0;
        let expected = w.terrain.equipment.clone();
        let ledger = w.industry.ledger();
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save_v14_fixture(&path).unwrap();
        let mut saved: Save = rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        saved.version = 10;
        let ip = path
            .with_extension("industry")
            .join(format!("{}.rkyv", saved.industry_archive.as_ref().unwrap()));
        let archive = crate::industry_data::read_v7(&ip).unwrap();
        std::fs::remove_file(&ip).unwrap();
        crate::industry_data::write_v3_fixture(&ip, &archive).unwrap();
        let mut bytes = b"DNG3D001".to_vec();
        bytes.extend(saved.pre_calendar_fixture());
        std::fs::write(&path, &bytes).unwrap();
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain.equipment, expected);
        assert_eq!(restored.industry.ledger(), ledger);
        assert_eq!(
            std::fs::read(path.with_extension("v10.bak")).unwrap(),
            bytes
        );
        for extension in ["chunks", "players", "entities", "industry"] {
            let original = path.with_extension(extension);
            let backup = dir.path().join(format!("world3d.v10.bak.{extension}"));
            for entry in std::fs::read_dir(original).unwrap() {
                let entry = entry.unwrap();
                assert_eq!(
                    std::fs::read(entry.path()).unwrap(),
                    std::fs::read(backup.join(entry.file_name())).unwrap()
                );
            }
        }
        restored.save(&path).unwrap();
        let final_save: Save = rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        assert_eq!(final_save.version, regions::WORLD_VERSION);
        assert_eq!(VoxelWorld::load(&path).unwrap().industry.ledger(), ledger);
    }

    #[test]
    fn version_twelve_migration_preserves_thermal_facts_and_all_archive_backups() {
        let (mut w, _) = world();
        place_tank(&mut w);
        crate::process::fill_water(w.terrain.equipment.get_mut(&1).unwrap(), 2000.0, 300.0)
            .unwrap();
        let mut vessel = w.terrain.equipment[&1].clone();
        vessel.id = 2;
        vessel.origin = [4, 81, 15];
        vessel.kind = EquipmentKind::Vessel;
        vessel.contents.clear();
        vessel.internal_energy_j = 0.0;
        let energy = crate::process::charge(&mut vessel, [1000.0, 1000.0], 320.0).unwrap();
        w.terrain.equipment.insert(2, vessel);
        let mut pipe = w.terrain.equipment[&1].clone();
        pipe.id = 3;
        pipe.kind = EquipmentKind::Pipe;
        pipe.origin = [10, 81, 15];
        pipe.contents.clear();
        pipe.internal_energy_j = 0.0;
        pipe.pipe_ends = Some([0, 4]);
        let mut rack = pipe.clone();
        rack.id = 4;
        rack.kind = EquipmentKind::PipeRack;
        rack.pipe_ends = None;
        w.terrain.equipment.insert(3, pipe);
        w.terrain.equipment.insert(4, rack);
        *w.industry.next_equipment_id_for_test_mut() = 5;
        w.industry.ledger_for_test_mut().hydro_injected_moles = [1000.0, 1000.0];
        w.industry.ledger_for_test_mut().hydro_injected_energy_j = energy;
        w.industry.ledger_for_test_mut().heat_added_j = 123.0;
        w.terrain.equipment.get_mut(&1).unwrap().tank_size = Some(exa_protocol::TankSize {
            diameter: 3,
            height: 5,
        });
        let expected = w.terrain.equipment.clone();
        let ledger = w.industry.ledger();
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save_v14_fixture(&path).unwrap();
        let mut saved: Save = rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        saved.version = 12;
        let ip = path
            .with_extension("industry")
            .join(format!("{}.rkyv", saved.industry_archive.as_ref().unwrap()));
        let archive = crate::industry_data::read_v7(&ip).unwrap();
        std::fs::remove_file(&ip).unwrap();
        crate::industry_data::write_v5_fixture(&ip, &archive).unwrap();
        let mut bytes = b"DNG3D001".to_vec();
        bytes.extend(saved.pre_calendar_fixture());
        std::fs::write(&path, &bytes).unwrap();
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain.equipment, expected);
        assert_eq!(restored.industry.ledger(), ledger);
        assert_eq!(
            std::fs::read(path.with_extension("v12.bak")).unwrap(),
            bytes
        );
        for extension in ["chunks", "players", "entities", "industry"] {
            let original = path.with_extension(extension);
            let backup = dir.path().join(format!("world3d.v12.bak.{extension}"));
            for entry in std::fs::read_dir(original).unwrap() {
                let entry = entry.unwrap();
                assert_eq!(
                    std::fs::read(entry.path()).unwrap(),
                    std::fs::read(backup.join(entry.file_name())).unwrap()
                );
            }
        }
        restored.save(&path).unwrap();
        let final_save: Save = rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        assert_eq!(final_save.version, regions::WORLD_VERSION);
        assert_eq!(VoxelWorld::load(&path).unwrap().industry.ledger(), ledger);
    }

    #[test]
    fn version_eleven_migration_preserves_thermal_facts_and_all_archive_backups() {
        let (mut w, _) = world();
        place_tank(&mut w);
        crate::process::fill_water(w.terrain.equipment.get_mut(&1).unwrap(), 2000.0, 300.0)
            .unwrap();
        let mut vessel = w.terrain.equipment[&1].clone();
        vessel.id = 2;
        vessel.origin = [4, 81, 15];
        vessel.kind = EquipmentKind::Vessel;
        vessel.contents.clear();
        vessel.internal_energy_j = 0.0;
        let energy = crate::process::charge(&mut vessel, [1000.0, 1000.0], 320.0).unwrap();
        w.terrain.equipment.insert(2, vessel);
        let mut pipe = w.terrain.equipment[&1].clone();
        pipe.id = 3;
        pipe.kind = EquipmentKind::Pipe;
        pipe.origin = [10, 81, 15];
        pipe.contents.clear();
        pipe.internal_energy_j = 0.0;
        pipe.pipe_ends = Some([0, 4]);
        let mut rack = pipe.clone();
        rack.id = 4;
        rack.kind = EquipmentKind::PipeRack;
        rack.pipe_ends = None;
        w.terrain.equipment.insert(3, pipe);
        w.terrain.equipment.insert(4, rack);
        *w.industry.next_equipment_id_for_test_mut() = 5;
        w.industry.ledger_for_test_mut().hydro_injected_moles = [1000.0, 1000.0];
        w.industry.ledger_for_test_mut().hydro_injected_energy_j = energy;
        w.industry.ledger_for_test_mut().heat_added_j = 123.0;
        let expected = w.terrain.equipment.clone();
        let ledger = w.industry.ledger();
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save_v14_fixture(&path).unwrap();
        let mut saved: Save = rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        saved.version = 11;
        let ip = path
            .with_extension("industry")
            .join(format!("{}.rkyv", saved.industry_archive.as_ref().unwrap()));
        let archive = crate::industry_data::read_v7(&ip).unwrap();
        std::fs::remove_file(&ip).unwrap();
        crate::industry_data::write_v4_fixture(&ip, &archive).unwrap();
        let mut bytes = b"DNG3D001".to_vec();
        bytes.extend(saved.pre_calendar_fixture());
        std::fs::write(&path, &bytes).unwrap();
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain.equipment, expected);
        assert_eq!(restored.industry.ledger(), ledger);
        assert_eq!(
            std::fs::read(path.with_extension("v11.bak")).unwrap(),
            bytes
        );
        for extension in ["chunks", "players", "entities", "industry"] {
            let original = path.with_extension(extension);
            let backup = dir.path().join(format!("world3d.v11.bak.{extension}"));
            for entry in std::fs::read_dir(original).unwrap() {
                let entry = entry.unwrap();
                assert_eq!(
                    std::fs::read(entry.path()).unwrap(),
                    std::fs::read(backup.join(entry.file_name())).unwrap()
                );
            }
        }
        restored.save(&path).unwrap();
        let final_save: Save = rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        assert_eq!(final_save.version, regions::WORLD_VERSION);
        assert_eq!(VoxelWorld::load(&path).unwrap().industry.ledger(), ledger);
    }

    #[test]
    fn unsupported_property_revision_refuses_load_without_changing_saved_facts() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save(&path).unwrap();
        let manifest_bytes = std::fs::read(&path).unwrap();
        let manifest: Save = rmp_serde::from_slice(&manifest_bytes[8..]).unwrap();
        let ip = path
            .with_extension("industry")
            .join(format!("{}.rkyv", manifest.industry_archive.unwrap()));
        let mut archive = crate::industry_data::read(&ip).unwrap();
        archive.thermo_revision = "future-incompatible-model".into();
        std::fs::remove_file(&ip).unwrap();
        crate::industry_data::write_new(&ip, &archive).unwrap();
        let archived_bytes = std::fs::read(&ip).unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), manifest_bytes);
        assert_eq!(std::fs::read(&ip).unwrap(), archived_bytes);
    }

    #[test]
    fn malformed_saved_column_design_refuses_load_without_rewriting_archives() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save(&path).unwrap();
        let manifest_bytes = std::fs::read(&path).unwrap();
        let manifest: Save = rmp_serde::from_slice(&manifest_bytes[8..]).unwrap();
        let ip = path
            .with_extension("industry")
            .join(format!("{}.rkyv", manifest.industry_archive.unwrap()));
        let mut archive = crate::industry_data::read(&ip).unwrap();
        archive.equipment[0].kind = "game:column".into();
        archive.equipment[0].column_design = Some(vec![0xff]);
        std::fs::remove_file(&ip).unwrap();
        crate::industry_data::write_new(&ip, &archive).unwrap();
        let malformed = std::fs::read(&ip).unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), manifest_bytes);
        assert_eq!(std::fs::read(&ip).unwrap(), malformed);
        assert!(!path.with_extension("v11.bak").exists());
    }

    #[test]
    fn malformed_saved_tank_size_refuses_load_without_rewriting_archives() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save(&path).unwrap();
        let manifest_bytes = std::fs::read(&path).unwrap();
        let manifest: Save = rmp_serde::from_slice(&manifest_bytes[8..]).unwrap();
        let ip = path
            .with_extension("industry")
            .join(format!("{}.rkyv", manifest.industry_archive.unwrap()));
        let mut archive = crate::industry_data::read(&ip).unwrap();
        archive.equipment[0].tank_size = Some([1, 12]);
        std::fs::remove_file(&ip).unwrap();
        crate::industry_data::write_new(&ip, &archive).unwrap();
        let malformed = std::fs::read(&ip).unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), manifest_bytes);
        assert_eq!(std::fs::read(&ip).unwrap(), malformed);
        assert!(!path.with_extension("v11.bak").exists());
    }

    #[test]
    fn water_exchange_ledger_and_stale_batches_are_atomic() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        let (yaw, pitch) = aim(&w, [0.0, 82.4, 16.0]);
        let p = w.players.get_mut(&1).unwrap();
        p.character.yaw = yaw;
        p.character.pitch = pitch;
        w.exchange_water(1, 1, Some((100.0, 293.15))).unwrap();
        let contents = w.terrain.equipment[&1].contents.clone();
        let ledger = w.industry.ledger();
        let (revision, input) = w.industry_input().unwrap();
        let step = crate::process::solve(&input, 0.2).unwrap();
        w.exchange_water(1, 1, Some((100.0, 293.15))).unwrap();
        assert!(!w.apply_industry_result(revision, Ok(step)));
        assert!((w.terrain.equipment[&1].contents[0].moles - 2.0 * contents[0].moles).abs() < 1e-9);
        let before = w.terrain.equipment[&1].clone();
        let before_ledger = w.industry.ledger();
        for invalid in [(f64::NAN, 293.15), (1e12, 293.15), (10.0, -1.0)] {
            assert!(w.exchange_water(1, 1, Some(invalid)).is_err());
            assert_eq!(w.terrain.equipment[&1], before);
            assert_eq!(w.industry.ledger(), before_ledger);
        }
        w.exchange_water(1, 1, None).unwrap();
        assert!(w.terrain.equipment[&1].contents.is_empty());
        assert!(
            (w.industry.ledger().injected_moles - w.industry.ledger().drained_moles).abs() < 1e-9
        );
        assert!(
            (w.industry.ledger().injected_energy_j - w.industry.ledger().drained_energy_j).abs()
                < 1e-5
        );
        assert_eq!(
            w.industry.ledger().injected_moles,
            ledger.injected_moles * 2.0
        );
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save(&path).unwrap();
        assert_eq!(
            VoxelWorld::load(&path).unwrap().industry.ledger(),
            w.industry.ledger()
        );
        assert!(
            w.apply_industry_result(w.industry.revision(), Err("错误".repeat(100))),
            "Failed batch was not recorded"
        );
        assert!(w.terrain.equipment[&1].valid());
    }

    #[test]
    fn configure_revision_and_untrusted_results_preserve_facts() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        let e = w.terrain.equipment.get_mut(&1).unwrap();
        e.kind = EquipmentKind::Pump;
        let (yaw, pitch) = aim(&w, [-0.5, 81.5, 15.5]);
        w.tick = 6;
        let old = w.terrain.equipment[&1].revision;
        w.configure_equipment(1, 1, old, yaw, pitch, true, 1.0, false)
            .unwrap();
        assert_eq!(w.players[&1].pending_sounds(), 1);
        w.tick = 12;
        assert!(w
            .configure_equipment(1, 1, old, yaw, pitch, false, 1.0, false)
            .is_err());
        let expected = w.terrain.equipment[&1].clone();
        let (revision, input) = w.industry_input().unwrap();
        let step = crate::process::solve(&input, 0.2).unwrap();
        assert!(w.apply_industry_result(revision, Ok(step)));
        assert_eq!(w.terrain.equipment[&1].revision, expected.revision);
        let unchanged = w.industry.revision();
        let (_, input) = w.industry_input().unwrap();
        assert!(w.apply_industry_result(unchanged, crate::process::solve(&input, 0.2)));
        assert_eq!(
            w.industry.revision(),
            unchanged,
            "steady-state facts must not rebroadcast"
        );
        let (revision, mut input) = w.industry_input().unwrap();
        input[0].contents.push(MaterialAmount {
            material: "game:water".into(),
            moles: 1.0,
        });
        w.apply_industry_result(
            revision,
            Ok(crate::process::FlowStep {
                devices: input,
                pump_work_j: 0.0,
            }),
        );
        assert_eq!(w.terrain.equipment[&1].contents, expected.contents);
        assert!(
            w.terrain.equipment[&1]
                .reading
                .as_ref()
                .unwrap()
                .status
                .contains("暂停"),
            "Invalid result did not pause the device"
        );
    }

    #[test]
    fn cross_chunk_build_remove_and_nonempty_rejection_are_atomic() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        assert_eq!(w.players[&1].pending_sounds(), 1);
        let e = &w.terrain.equipment[&1];
        assert_eq!(e.origin, [-1, 81, 15]);
        assert_eq!(
            occupied_cells(e)
                .iter()
                .map(|p| [p[0].div_euclid(16), p[2].div_euclid(16)])
                .collect::<BTreeSet<_>>()
                .len(),
            4
        );
        assert_eq!(
            w.players[&1].character.inventory.slots[0]
                .as_ref()
                .unwrap()
                .quantity,
            1
        );
        w.tick = 6;
        let remove = remove(&w, 1);
        w.terrain
            .equipment
            .get_mut(&1)
            .unwrap()
            .contents
            .push(MaterialAmount {
                material: "game:water".into(),
                moles: 55.5,
            });
        let bag = w.players[&1].character.inventory.clone();
        assert!(
            w.apply_equipment_command(1, remove.clone())
                .unwrap_err()
                .to_string()
                .contains("物料"),
            "Missing nonempty device warning"
        );
        assert_eq!(w.players[&1].character.inventory, bag);
        w.terrain.equipment.get_mut(&1).unwrap().contents.clear();
        assert_eq!(w.players[&1].pending_sounds(), 1);
        w.apply_equipment_command(1, remove.clone()).unwrap();
        assert_eq!(w.players[&1].pending_sounds(), 2);
        let bag = w.players[&1].character.inventory.clone();
        w.tick = 12;
        assert!(w.apply_equipment_command(1, remove).is_err());
        assert_eq!(w.players[&1].pending_sounds(), 2);
        assert_eq!(w.players[&1].character.inventory, bag);
        assert!(w.terrain.equipment.is_empty());
        assert_eq!(bag.slots[0].as_ref().unwrap().quantity, 2);
        assert_eq!(w.industry.next_equipment_id(), 2);
        place_tank(&mut w);
        assert!(w.terrain.equipment.contains_key(&2));
        assert!(!w.terrain.equipment.contains_key(&1));
    }
    #[test]
    fn worker_cannot_change_explicit_pipe_geometry_during_a_process_commit() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        let d = w.terrain.equipment.get_mut(&1).unwrap();
        d.kind = EquipmentKind::Pipe;
        let ledger = w.industry.ledger();
        let (revision, mut ds) = w.industry_input().unwrap();
        ds[0].pipe_ends = Some([0, 4]);
        assert!(ds[0].valid());
        assert!(w.apply_industry_result(
            revision,
            Ok(crate::process::FlowStep {
                devices: ds,
                pump_work_j: 0.0
            })
        ));
        assert_eq!(w.terrain.equipment[&1].pipe_ends, None);
        assert_eq!(w.industry.ledger(), ledger);
        assert!(
            w.terrain.equipment[&1]
                .reading
                .as_ref()
                .unwrap()
                .status
                .contains("暂停"),
            "Invalid geometry did not pause the device"
        );
    }

    #[test]
    fn utility_build_recover_and_worker_inventory_are_atomic() {
        use exa_protocol::UtilityInventory::{DrinkingWater, Fuel};
        for kind in [
            EquipmentKind::Generator,
            EquipmentKind::Cable,
            EquipmentKind::WaterIntake,
            EquipmentKind::WaterPurifier,
        ] {
            let (mut w, _rx) = world();
            let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
            assert!(bag
                .slots
                .iter()
                .flatten()
                .all(|e| !e.item_id.starts_with("exa:utility/")));
            bag.slots[0] = Some(InventoryEntry {
                item_id: kind.item_id().into(),
                quantity: 1,
                instance: None,
            });
            let before = bag.clone();
            let (yaw, pitch) = aim(&w, [-0.5, 81.0, 15.5]);
            let place = |axis| EquipmentCommand::Place {
                target: [-1, 80, 15],
                yaw,
                pitch,
                kind,
                axis,
                tank_size: None,
                column_design: None,
                inventory_revision: before.revision,
                slot: 0,
            };
            assert!(w.apply_equipment_command(1, place(1)).is_err());
            assert_eq!(w.players[&1].character.inventory, before);
            assert!(w.terrain.equipment.is_empty());
            w.apply_equipment_command(1, place(0)).unwrap();
            assert!(w.players[&1].character.inventory.slots[0].is_none());
            let d = &w.terrain.equipment[&1];
            assert_eq!(d.kind, kind);
            assert_eq!(d.origin, [-1, 81, 15]);
            assert_eq!(d.utility, kind.initial_utility());
            assert!(d.is_empty() && !d.enabled && !d.unit_enabled);
            let dir = directory();
            let path = dir.path().join("world.bin");
            w.save(&path).unwrap();
            let restored = VoxelWorld::load(&path).unwrap();
            assert_eq!(restored.terrain.equipment[&1], *d);
            w.tick += 6;
            assert!(w.apply_equipment_command(1, place(0)).is_err());
            let (yaw, pitch) = aim(&w, [-0.5, 81.5, 15.5]);
            let remove = || EquipmentCommand::Remove {
                id: 1,
                revision: 1,
                yaw,
                pitch,
                inventory_revision: before.revision + 1,
            };
            let stock = match kind {
                EquipmentKind::Generator => Some(Fuel(1)),
                EquipmentKind::WaterPurifier => Some(DrinkingWater(1)),
                _ => None,
            };
            w.terrain.equipment.get_mut(&1).unwrap().utility = stock;
            let (revision, input) = w.industry_input().unwrap();
            let mut step = crate::process::solve(&input, 0.2).unwrap();
            assert_eq!(step.devices[0].utility, stock);
            assert!(step.devices[0].valid());
            if stock.is_some() {
                step.devices[0].utility = kind.initial_utility();
                assert!(w.apply_industry_result(revision, Ok(step)));
                let d = &w.terrain.equipment[&1];
                assert_eq!(d.utility, stock);
                assert!(
                    d.reading.as_ref().unwrap().status.contains("暂停"),
                    "Invalid inventory did not pause the device"
                );
                assert!(
                    w.apply_equipment_command(1, remove())
                        .unwrap_err()
                        .to_string()
                        .contains("仍有物料"),
                    "Missing residual material warning"
                );
                assert_eq!(w.terrain.equipment[&1].utility, stock);
                assert!(w.players[&1].character.inventory.slots[0].is_none());
                w.terrain.equipment.get_mut(&1).unwrap().utility = kind.initial_utility();
            }
            w.apply_equipment_command(1, remove()).unwrap();
            assert!(w.terrain.equipment.is_empty());
            assert_eq!(w.players[&1].character.inventory.slots, before.slots);
            assert_eq!(
                w.players[&1].character.inventory.revision,
                before.revision + 2
            );
        }
    }

    #[test]
    fn utility_cable_can_be_built_against_a_machine_across_chunk_boundary() {
        let (mut w, _rx) = world();
        for (kind, point, target) in [
            (EquipmentKind::Generator, [-0.5, 81.0, 15.5], [-1, 80, 15]),
            (EquipmentKind::Cable, [-0.5, 81.5, 15.5], [-1, 81, 15]),
        ] {
            let (yaw, pitch) = aim(&w, point);
            let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
            bag.slots[0] = Some(InventoryEntry {
                item_id: kind.item_id().into(),
                quantity: 1,
                instance: None,
            });
            let inventory_revision = bag.revision;
            w.apply_equipment_command(
                1,
                EquipmentCommand::Place {
                    target,
                    yaw,
                    pitch,
                    kind,
                    axis: 0,
                    tank_size: None,
                    column_design: None,
                    inventory_revision,
                    slot: 0,
                },
            )
            .unwrap();
            w.tick += 6;
        }
        assert_eq!(w.terrain.equipment[&2].origin, [-1, 81, 16]);
        let (_, devices) = w.industry_input().unwrap();
        assert_eq!(crate::process::topology(&devices).unwrap().len(), 2);
    }

    #[test]
    fn utility_names_are_not_accepted_in_v7_archives() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        let mut archive = crate::industry_data::IndustryArchive::capture(
            &w.terrain,
            w.world_seed,
            w.tick,
            uuid::Uuid::new_v4().to_string(),
            w.industry.revision(),
            w.industry.next_equipment_id(),
            w.industry.ledger(),
        )
        .unwrap();
        for name in [
            "game:generator",
            "game:cable",
            "game:water_intake",
            "game:water_purifier",
        ] {
            archive.equipment[0].kind = name.into();
            let dir = directory();
            let path = dir.path().join("v7.rkyv");
            crate::industry_data::write_v7_fixture(&path, archive.clone()).unwrap();
            assert!(crate::industry_data::read_v7(&path)
                .unwrap_err()
                .to_string()
                .contains("unknown saved equipment kind"));
        }
    }

    #[test]
    fn pipes_keep_all_three_axes_and_reject_invalid_build_inputs() {
        for axis in 0..3 {
            let (mut w, _rx) = world();
            w.players.get_mut(&1).unwrap().character.inventory.selected = 1;
            let bag = w.players[&1].character.inventory.clone();
            let (yaw, pitch) = aim(&w, [-0.5, 81.0, 15.5]);
            let command = |axis, yaw, revision| EquipmentCommand::Place {
                target: [-1, 80, 15],
                yaw,
                pitch,
                kind: EquipmentKind::Pipe,
                axis,
                tank_size: None,
                column_design: None,
                inventory_revision: revision,
                slot: 1,
            };
            for invalid in [
                command(3, yaw, bag.revision),
                command(axis, f32::NAN, bag.revision),
                command(axis, yaw, bag.revision + 1),
            ] {
                assert!(w.apply_equipment_command(1, invalid).is_err());
                assert_eq!(w.players[&1].character.inventory, bag);
                assert!(w.terrain.equipment.is_empty());
            }
            w.apply_equipment_command(1, command(axis, yaw, bag.revision))
                .unwrap();
            assert_eq!(w.terrain.equipment[&1].axis, axis);
            assert_eq!(
                w.players[&1].character.inventory.slots[1]
                    .as_ref()
                    .unwrap()
                    .quantity,
                15
            );
            let dir = directory();
            let path = dir.path().join("world3d.bin");
            w.save(&path).unwrap();
            assert_eq!(
                VoxelWorld::load(&path).unwrap().terrain.equipment,
                w.terrain.equipment
            );
        }
    }

    #[test]
    fn kit_capacity_and_obstructed_placement_never_partially_commit() {
        let (mut w, _rx) = world();
        let p = w.players.get_mut(&1).unwrap();
        p.character.inventory.slots.fill(Some(InventoryEntry {
            instance: None,
            item_id: "Full".into(),
            quantity: 64,
        }));
        p.character.inventory.slots[0] = Some(InventoryEntry {
            instance: None,
            item_id: TANK_ITEM.into(),
            quantity: 62,
        });
        let bag = p.character.inventory.clone();
        assert!(w.industry_kit(1).is_err());
        assert_eq!(w.players[&1].character.inventory, bag);
        w.terrain.set([0, 82, 16], STONE);
        let (yaw, pitch) = aim(&w, [-0.5, 81.0, 15.5]);
        assert!(w
            .apply_equipment_command(
                1,
                EquipmentCommand::Place {
                    target: [-1, 80, 15],
                    yaw,
                    pitch,
                    kind: EquipmentKind::Tank,
                    axis: 0,
                    tank_size: None,
                    column_design: None,
                    inventory_revision: bag.revision,
                    slot: 0
                }
            )
            .is_err());
        assert_eq!(w.players[&1].character.inventory, bag);
        assert_eq!(w.industry.next_equipment_id(), 1);
        assert!(w.terrain.equipment.is_empty());
    }

    #[test]
    fn stale_revision_teleport_and_block_overlap_are_rejected() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        w.tick = 6;
        let mut stale = remove(&w, 1);
        if let EquipmentCommand::Remove { revision, .. } = &mut stale {
            *revision += 1;
        }
        let bag = w.players[&1].character.inventory.clone();
        assert!(
            w.apply_equipment_command(1, stale)
                .unwrap_err()
                .to_string()
                .contains("已变化"),
            "Missing stale revision warning"
        );
        assert_eq!(w.players[&1].character.inventory, bag);
        let old_position = w.players[&1].character.body.position;
        w.chat(1, "/tp 0 81 16".into()).unwrap();
        w.finish_travel();
        assert_eq!(w.players[&1].character.body.position, old_position);
        assert!(
            w.players[&1]
                .actions
                .command_log
                .last()
                .unwrap()
                .text
                .contains("占用"),
            "Missing occupied teleport warning"
        );
        let p = w.players.get_mut(&1).unwrap();
        p.character.inventory.selected = 2;
        p.character.inventory.slots[2] = Some(InventoryEntry {
            instance: None,
            item_id: "exa:stone".into(),
            quantity: 3,
        });
        let bag = p.character.inventory.clone();
        let (yaw, pitch) = aim(&w, [-0.99, 81.0, 15.01]);
        w.edit_block(
            1,
            BlockEdit {
                target: [-1, 80, 15],
                expected: STONE,
                yaw,
                pitch,
                place: true,
                slot: 2,
                inventory_revision: bag.revision,
            },
        );
        assert!(!w.players[&1].actions.container_error.is_empty());
        assert_eq!(w.players[&1].character.inventory, bag);
        assert_eq!(w.terrain.get([-1, 81, 15]), AIR);
    }

    #[test]
    fn visible_cross_chunk_device_is_sent_once_and_unloaded_as_a_whole() {
        let (mut w, mut rx) = world();
        place_tank(&mut w);
        w.players.get_mut(&1).unwrap().view.sent_columns =
            BTreeSet::from([[-1, 0], [0, 0], [-1, 1], [0, 1]]);
        w.broadcast_equipment();
        assert!(
            matches!(rx.try_recv().unwrap(), ServerMessage::EquipmentState { devices, .. } if devices.len() == 1)
        );
        w.broadcast_equipment();
        assert!(rx.try_recv().is_err());
        let mut remote = w.terrain.equipment[&1].clone();
        remote.id = 2;
        remote.origin = [160, 81, 160];
        w.terrain.equipment.insert(2, remote);
        *w.industry.revision_for_test_mut() += 1;
        w.broadcast_equipment();
        assert!(rx.try_recv().is_err(), "remote edit resent local equipment");
        w.terrain.equipment.remove(&2);
        *w.industry.revision_for_test_mut() += 1;
        w.broadcast_equipment();
        assert!(
            rx.try_recv().is_err(),
            "remote removal resent local equipment"
        );
        w.players.get_mut(&1).unwrap().view.sent_columns = BTreeSet::from([[0, 1]]);
        w.broadcast_equipment();
        assert!(
            matches!(rx.try_recv().unwrap(), ServerMessage::EquipmentState { devices, .. } if devices.len() == 1)
        );
        w.players.get_mut(&1).unwrap().view.sent_columns = BTreeSet::from([[1, 1]]);
        w.broadcast_equipment();
        assert!(
            matches!(rx.try_recv().unwrap(), ServerMessage::EquipmentState { devices, .. } if devices.is_empty())
        );
        assert_eq!(w.terrain.equipment.len(), 1);
    }

    #[test]
    fn industry_facts_roundtrip_and_missing_corrupt_archive_preserve_world() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        w.terrain
            .equipment
            .get_mut(&1)
            .unwrap()
            .contents
            .push(MaterialAmount {
                material: "game:water".into(),
                moles: 100.0,
            });
        w.terrain.equipment.get_mut(&1).unwrap().internal_energy_j = 1234.5;
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save(&path).unwrap();
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain.equipment, w.terrain.equipment);
        assert_eq!(restored.industry.next_equipment_id(), 2);
        let inventory = restored.saved_players[&[1; 16]].restore().unwrap().1;
        assert_eq!(inventory.slots, w.players[&1].character.inventory.slots);
        assert_eq!(
            inventory.selected,
            w.players[&1].character.inventory.selected
        );
        assert_eq!(inventory.revision, 0);
        let bytes = std::fs::read(&path).unwrap();
        let saved: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        let ip = path
            .with_extension("industry")
            .join(format!("{}.rkyv", saved.industry_archive.unwrap()));
        let archive = std::fs::read(&ip).unwrap();
        std::fs::remove_file(&ip).unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        std::fs::write(&ip, &archive[..archive.len() - 1]).unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn v7_world_is_backed_up_and_migrated_without_industrial_backfill() {
        let (w, _rx) = world();
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save_v14_fixture(&path).unwrap();
        let mut saved: Save = rmp_serde::from_slice(&std::fs::read(&path).unwrap()[8..]).unwrap();
        saved.version = 7;
        saved.industry_archive = None;
        let mut bytes = b"DNG3D001".to_vec();
        bytes.extend(saved.pre_calendar_fixture());
        std::fs::write(&path, &bytes).unwrap();
        let migrated = VoxelWorld::load(&path).unwrap();
        assert!(migrated.terrain.equipment.is_empty());
        assert_eq!(migrated.terrain.blocks, w.terrain.blocks);
        assert_eq!(std::fs::read(path.with_extension("v7.bak")).unwrap(), bytes);
        for extension in ["chunks", "players", "entities", "industry"] {
            let original = path.with_extension(extension);
            let backup = dir.path().join(format!("world3d.v7.bak.{extension}"));
            for file in std::fs::read_dir(original).unwrap() {
                let file = file.unwrap();
                assert_eq!(
                    std::fs::read(file.path()).unwrap(),
                    std::fs::read(backup.join(file.file_name())).unwrap()
                );
            }
        }
        migrated.save(&path).unwrap();
        assert_eq!(
            VoxelWorld::load(&path).unwrap().terrain.blocks,
            w.terrain.blocks
        );
    }

    #[test]
    fn invalid_facts_and_interrupted_commit_cannot_replace_previous_world() {
        let (mut w, _rx) = world();
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        w.save(&path).unwrap();
        let old_bytes = std::fs::read(&path).unwrap();
        place_tank(&mut w);
        std::fs::write(path.with_extension("tmp"), b"interrupted transaction").unwrap();
        assert!(w.save(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), old_bytes);
        let old = VoxelWorld::load(&path).unwrap();
        assert!(old.terrain.equipment.is_empty());
        assert_eq!(
            old.saved_players[&[1; 16]].restore().unwrap().1.slots[0]
                .as_ref()
                .unwrap()
                .quantity,
            2
        );
        std::fs::remove_file(path.with_extension("tmp")).unwrap();
        w.save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let saved: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        let ip = path
            .with_extension("industry")
            .join(format!("{}.rkyv", saved.industry_archive.unwrap()));
        let valid = crate::industry_data::read(&ip).unwrap();
        for case in 0..4 {
            let mut invalid = valid.clone();
            match case {
                0 => invalid.equipment.push(invalid.equipment[0].clone()),
                1 => invalid.equipment[0].kind = "unknown:device".into(),
                2 => invalid.equipment[0]
                    .contents
                    .push(crate::industry_data::Component {
                        material: "game:water".into(),
                        moles: f64::NAN,
                    }),
                _ => invalid.equipment[0].origin[1] = 80,
            }
            std::fs::remove_file(&ip).unwrap();
            crate::industry_data::write_new(&ip, &invalid).unwrap();
            assert!(VoxelWorld::load(&path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn nonfinite_work_and_bad_mass_only_pause_a_charged_tank() {
        let (mut w, _rx) = world();
        place_tank(&mut w);
        let (yaw, pitch) = aim(&w, [0.0, 82.4, 16.0]);
        let p = w.players.get_mut(&1).unwrap();
        p.character.yaw = yaw;
        p.character.pitch = pitch;
        w.exchange_water(1, 1, Some((100.0, 293.15))).unwrap();
        let ledger = w.industry.ledger();
        let before = w.terrain.equipment[&1].clone();
        assert!(!before.contents.is_empty());
        for pump_work_j in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
            let mut forged = before.clone();
            forged.contents[0].moles *= 2.0;
            let step = crate::process::FlowStep {
                devices: vec![forged],
                pump_work_j,
            };
            assert!(w.apply_industry_result(w.industry.revision(), Ok(step)));
            let mut actual = w.terrain.equipment[&1].clone();
            assert!(
                actual.reading.take().unwrap().status.contains("暂停"),
                "Invalid tank result did not pause the device"
            );
            actual.reading = before.reading.clone();
            assert_eq!(actual, before);
            assert_eq!(w.industry.ledger(), ledger);
        }
    }
}
