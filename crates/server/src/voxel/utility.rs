//! Immediate survival device transactions. Only the latest reply lives on Player.
use super::*;
use crate::industry_data::{ExchangeLedger, UtilityLedger};
use exa_model::utility::GeneratorFuel;
use exa_simulation::utility::{TransferChange, TransferRequest};

#[cfg(test)]
mod tests;

impl VoxelWorld {
    pub(super) fn utility_command(&mut self, player: u32, request: UtilityRequest) {
        // The network independently checks the outer generation. Never let an
        // unrelated session or life advance this player's request watermark.
        if self.mode != GameMode::Survival
            || !(1..=i32::MAX as u32).contains(&player)
            || request.player_id != player
            || request.generation == 0
            || !self.matches_life(player, request.generation)
            || !(1..=i64::MAX as u64).contains(&request.request_id)
        {
            return;
        }
        let p = &self.players[&player];
        if p.profile.uuid.is_none()
            || p.connection.tx.is_closed()
            || p.character.hp <= 0
            || p.actions
                .utility_reply
                .as_ref()
                .is_some_and(|r| request.request_id <= r.request_id)
        {
            return;
        }

        let result = self.apply_utility(player, request);
        let success = result.is_ok();
        let message = result.unwrap_or_else(|e| e.to_string());
        self.players.get_mut(&player).unwrap().actions.utility_reply = Some(UtilityResult {
            request_id: request.request_id,
            id: if request.id <= i64::MAX as u64 {
                request.id
            } else {
                0
            },
            success,
            message: if message.len() <= UTILITY_MESSAGE_BYTES {
                message
            } else {
                "设备操作失败。".into()
            },
        });
    }

    fn apply_utility(&mut self, player: u32, request: UtilityRequest) -> Result<String> {
        self.require_external_access(player)?;
        let p = &self.players[&player];
        anyhow::ensure!(
            p.actions.open_container.is_none()
                && p.actions.rest.is_none()
                && p.actions.dressing.is_none()
                && p.actions.craft_action.is_none(),
            "请先关闭容器或结束当前动作。"
        );
        anyhow::ensure!(self.tick >= p.actions.edit_after, "操作过快，请稍后重试。");
        let edit_after = self.tick.checked_add(6).context("操作时间已耗尽。")?;
        let revision = inventory::next_revision(self.industry.revision())
            .map_err(|_| anyhow::anyhow!("设备版本已耗尽。"))?;
        let id = request.id;
        anyhow::ensure!(
            (1..=i64::MAX as u64).contains(&id) && request.revision <= self.industry.revision(),
            "设备编号或版本无效。"
        );
        let old = self.terrain.equipment.get(&id).context("设备已被拆除。")?;
        anyhow::ensure!(old.id == id && old.valid(), "设备数据无效。");
        anyhow::ensure!(old.revision == request.revision, "设备已变化，请重试。");
        anyhow::ensure!(
            self.equipment_target(player, p, request.yaw, request.pitch)
                .is_some_and(|hit| hit.equipment == Some(id)),
            "设备太远或被遮挡。"
        );
        anyhow::ensure!(request.action.supports(old.kind), "此设备不支持该操作。");

        let mut changed = old.clone();
        let mut ledger = self.industry.ledger();
        let mut delta = UtilityLedger::default();
        let mut bag = None;
        let message = match request.action {
            UtilityAction::SetEnabled { enabled } => {
                anyhow::ensure!(enabled != old.enabled, "设备开关已处于该状态。");
                changed.enabled = enabled;
                if enabled {
                    "开关已开启，运行取决于资源和连接。"
                } else {
                    "开关已关闭。"
                }
                .into()
            }
            UtilityAction::LoadFuel {
                expected_inventory_revision,
                ..
            }
            | UtilityAction::CollectWater {
                expected_inventory_revision,
                ..
            } => {
                let transfer = match request.action {
                    UtilityAction::LoadFuel { slot, .. } => TransferRequest::LoadFuel { slot },
                    UtilityAction::CollectWater { servings, .. } => {
                        TransferRequest::CollectWater { servings }
                    }
                    _ => unreachable!(),
                };
                let candidate = transfer
                    .apply(
                        self.registry,
                        &p.character.inventory,
                        expected_inventory_revision,
                        old.utility,
                    )
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                changed.utility = Some(candidate.change.utility());
                bag = Some(candidate.inventory);
                match candidate.change {
                    TransferChange::Loaded {
                        added_millijoules, ..
                    } => {
                        delta.fuel_loaded_mj = added_millijoules;
                        "已装入一件燃料。".into()
                    }
                    TransferChange::Collected { taken_servings, .. } => {
                        delta.collected = u64::from(taken_servings);
                        format!("已领取 {taken_servings} 份饮用水。")
                    }
                }
            }
            UtilityAction::DiscardFuel {
                expected_millijoules,
            } => {
                anyhow::ensure!(!old.enabled, "请先关闭发电机。");
                let Some(UtilityInventory::Fuel(mj)) = old.utility else {
                    anyhow::bail!("燃料仓无效。")
                };
                anyhow::ensure!(
                    mj != 0 && mj == expected_millijoules,
                    "燃料已用完或余量已变化，请重新确认。"
                );
                let mut fuel = GeneratorFuel::from_millijoules(mj).context("燃料余量无效。")?;
                delta.fuel_discarded_mj = fuel.discard();
                changed.utility = Some(UtilityInventory::Fuel(fuel.remaining_millijoules()));
                "已丢弃全部剩余燃料，不返还物品。".into()
            }
            UtilityAction::DrainWater {
                expected_moles,
                expected_internal_energy_j,
            } => {
                drain(
                    &mut changed,
                    &mut ledger,
                    expected_moles,
                    expected_internal_energy_j,
                )?;
                "已排空罐内原水，未产出饮用水。".into()
            }
        };
        changed.reading = None;
        changed.revision = revision;
        anyhow::ensure!(changed.valid(), "设备更新无效。");
        ledger.utility = ledger
            .utility
            .checked_add(delta)
            .context("设备账目超出范围。")?;
        let after = self
            .terrain
            .equipment
            .iter()
            .map(|(key, device)| if *key == id { &changed } else { device });
        anyhow::ensure!(ledger.valid_for(after), "设备库存与账目不符。");

        // The industrial owner validates and commits the candidate before the
        // remaining player fields are assigned, which are infallible writes.
        self.industry.commit_device_ledger(
            &mut self.terrain.equipment,
            changed,
            revision,
            Some(ledger),
        )?;
        let p = self.players.get_mut(&player).unwrap();
        if let Some(bag) = bag {
            p.character.inventory = bag;
        }
        p.actions.edit_after = edit_after;
        self.survival_dirty = true;
        Ok(message)
    }
}

fn drain(tank: &mut Equipment, ledger: &mut ExchangeLedger, moles: f64, energy: f64) -> Result<()> {
    let [component] = tank.contents.as_slice() else {
        anyhow::bail!("只能排空装有单一原水的常压罐。")
    };
    anyhow::ensure!(
        component.moles.to_bits() == moles.to_bits()
            && tank.internal_energy_j.to_bits() == energy.to_bits(),
        "罐内水量或内能已变化，请重新确认。"
    );
    // drain_water validates material, temperature and capacity. Its returned
    // energy includes gravitational potential, unlike the confirmation field.
    let (removed, joules) =
        crate::process::drain_water(tank).map_err(|_| anyhow::anyhow!("原水成分或状态无效。"))?;
    let total_moles = ledger.drained_moles + removed;
    let total_j = ledger.drained_energy_j + joules;
    anyhow::ensure!(
        ledger.valid() && total_moles > ledger.drained_moles && total_j > ledger.drained_energy_j,
        "排水账目超出范围。"
    );
    ledger.drained_moles = total_moles;
    ledger.drained_energy_j = total_j;
    Ok(())
}
