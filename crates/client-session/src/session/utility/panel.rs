//! Panel path: capture a target, preflight, retain the plan in Rust, then
//! submit it once. Drop on close, loss of aim, selection change or failed
//! revalidation. Never reconstruct a confirmation from displayed numbers.
use super::*;
use exa_simulation::utility::{TransferChange, TransferRequest};
use std::time::{Duration, Instant};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UtilityIntent {
    SetEnabled(bool),
    LoadFuel(u8),
    CollectWater(u32),
    DiscardFuel,
    DrainWater,
}

/// Pending survives panel closure. Only the matching owner snapshot can
/// complete a request. Keep the result until the next submission or reset.
#[derive(Debug, Default, PartialEq, Eq)]
pub enum UtilityStatus {
    #[default]
    Idle,
    Pending {
        request_id: u64,
        id: u64,
    },
    Finished(UtilityResult),
    /// A newer receipt overtook this request. Never infer success or retry.
    Superseded {
        request_id: u64,
        id: u64,
    },
}

#[derive(Debug)]
pub struct UtilityPlan {
    target: UtilityTarget,
    action: UtilityAction,
    created: Instant,
    summary: String,
    source: Option<InventoryEntry>,
}

impl UtilityPlan {
    pub fn id(&self) -> u64 {
        self.target.id
    }

    /// Read-only details for the bridge, including the exact zero-based slot.
    pub fn action(&self) -> UtilityAction {
        self.action
    }

    pub fn summary(&self) -> &str {
        &self.summary
    }

    pub fn fuel_source(&self) -> Option<&InventoryEntry> {
        self.source.as_ref()
    }

    pub fn requires_confirmation(&self) -> bool {
        matches!(
            self.action,
            UtilityAction::DiscardFuel { .. } | UtilityAction::DrainWater { .. }
        )
    }
}

impl Session {
    pub fn utility_status(&self) -> &UtilityStatus {
        &self.utility_status
    }

    pub(in crate::session) fn observe_utility(&mut self, previous_generation: u32) {
        if previous_generation != self.life_generation() {
            self.utility_status = UtilityStatus::Idle;
            self.utility_login = Default::default();
        }
        if self.model.dead() {
            self.utility_status = UtilityStatus::Idle;
            return;
        }
        let Some(result) = self.utility_result() else {
            return;
        };
        let received = result.request_id;
        if let UtilityStatus::Pending { request_id, id } = self.utility_status {
            if received == request_id && result.id == id {
                self.utility_status = UtilityStatus::Finished(result.clone());
            } else if received > request_id {
                self.utility_status = UtilityStatus::Superseded { request_id, id };
            }
        }
        if let Some((_, ids)) = self.connection.request_sender() {
            ids.utility.observe(received);
        }
    }

    fn panel_device(
        &self,
        target: &UtilityTarget,
        yaw: f32,
        pitch: f32,
    ) -> Result<&Equipment, String> {
        let device = self.checked_utility_device(target, yaw, pitch)?;
        let ids = self.connection.request_ids().ok_or("连接已关闭。")?;
        if target.watermark != ids.utility.last() || target.geometry != device.geometry() {
            return Err("设备或操作已变化，请重新选择。".into());
        }
        if self.craft_pending().is_some() {
            return Err("请等待制作请求的回复。".into());
        }
        if ids.utility.exhausted() || device.revision >= i64::MAX as u64 {
            return Err("设备操作编号或版本已用尽。".into());
        }
        Ok(device)
    }

    /// Return only exact slots where one item currently fits. Run on panel
    /// refresh, not every frame. Use preflight_utility for individual errors.
    pub fn utility_fuel_choices(
        &self,
        target: &UtilityTarget,
        yaw: f32,
        pitch: f32,
    ) -> Result<Vec<UtilityPlan>, String> {
        let device = self.panel_device(target, yaw, pitch)?;
        if device.kind != EquipmentKind::Generator {
            return Err("只能给发电机装料。".into());
        }
        self.model
            .item_registry
            .as_ref()
            .ok_or("尚未收到物品目录。")?;
        Ok((0..INVENTORY_SLOTS as u8)
            .filter_map(|slot| {
                self.prepare_utility(target, device, UtilityIntent::LoadFuel(slot))
                    .ok()
            })
            .collect())
    }

    pub fn preflight_utility(
        &self,
        target: &UtilityTarget,
        intent: UtilityIntent,
        yaw: f32,
        pitch: f32,
    ) -> Result<UtilityPlan, String> {
        self.prepare_utility(target, self.panel_device(target, yaw, pitch)?, intent)
    }

    fn prepare_utility(
        &self,
        target: &UtilityTarget,
        device: &Equipment,
        intent: UtilityIntent,
    ) -> Result<UtilityPlan, String> {
        let bag = &self.model.inventory;
        let expected_inventory_revision = bag.revision;
        let transfer = |request: TransferRequest| -> Result<TransferChange, String> {
            let items = self
                .model
                .item_registry
                .as_ref()
                .ok_or("尚未收到物品目录。")?;
            request
                .apply(items, bag, expected_inventory_revision, device.utility)
                .map(|candidate| candidate.change)
                .map_err(|error| error.to_string())
        };
        let mut source = None;
        let (action, summary) = match intent {
            UtilityIntent::SetEnabled(enabled) => {
                if enabled == device.enabled {
                    return Err("开关已处于该状态。".into());
                }
                let verb = if enabled { "开启" } else { "关闭" };
                (
                    UtilityAction::SetEnabled { enabled },
                    format!("请求{verb}开关，实际运行取决于资源和连接。"),
                )
            }
            UtilityIntent::LoadFuel(slot) => {
                let TransferChange::Loaded {
                    added_millijoules, ..
                } = transfer(TransferRequest::LoadFuel { slot })?
                else {
                    return Err("燃料结算无效。".into());
                };
                let entry = bag.slots[usize::from(slot)]
                    .as_ref()
                    .ok_or("所选槽位为空。")?;
                source = Some(entry.clone());
                let name = self.model.item_label(&entry.item_id);
                (
                    UtilityAction::LoadFuel {
                        slot,
                        expected_inventory_revision,
                    },
                    format!(
                        "第 {} 格 · {name} × 1（持有 {}）· 增加 {added_millijoules} mJ",
                        slot + 1,
                        entry.quantity
                    ),
                )
            }
            UtilityIntent::CollectWater(servings) => {
                let TransferChange::Collected { taken_servings, .. } =
                    transfer(TransferRequest::CollectWater { servings })?
                else {
                    return Err("饮用水结算无效。".into());
                };
                (
                    UtilityAction::CollectWater {
                        servings,
                        expected_inventory_revision,
                    },
                    format!(
                        "整批领取 {} × {taken_servings} 到背包。",
                        self.model.item_label(DRINK)
                    ),
                )
            }
            UtilityIntent::DiscardFuel => {
                if device.enabled {
                    return Err("请先关闭发电机。".into());
                }
                let Some(UtilityInventory::Fuel(expected_millijoules)) = device.utility else {
                    return Err("请选择发电机。".into());
                };
                if expected_millijoules == 0 {
                    return Err("没有可丢弃的燃料。".into());
                }
                (
                    UtilityAction::DiscardFuel {
                        expected_millijoules,
                    },
                    format!(
                        "确认丢弃发电机 #{} 全部 {expected_millijoules} mJ 燃料？不返还物品。",
                        device.id
                    ),
                )
            }
            UtilityIntent::DrainWater => {
                let [water] = device.contents.as_slice() else {
                    return Err("只能排空装有单一原水的常压罐。".into());
                };
                let (moles, total_j) = exa_industry::process::drain_water(&mut device.clone())
                    .map_err(|_| "常压罐原水成分或状态无效。")?;
                if moles <= 0.0 || total_j <= 0.0 {
                    return Err("没有可排出的原水。".into());
                }
                // Invert process::fill_water's liters-to-moles conversion for display only.
                let liters = moles * exa_industry::process::WATER_MOLAR_MASS_KG;
                (
                    UtilityAction::DrainWater {
                        expected_moles: water.moles,
                        expected_internal_energy_j: device.internal_energy_j,
                    },
                    format!(
                        "排空常压罐 #{} 将损失全部原水（约 {} L），不会获得饮用水。\n\
                         物质的量约 {} mol，内能约 {} J。",
                        device.id,
                        drain_amount(liters),
                        drain_amount(moles),
                        drain_amount(device.internal_energy_j)
                    ),
                )
            }
        };
        if !action.supports(device.kind) {
            return Err("此设备不支持该操作。".into());
        }
        Ok(UtilityPlan {
            target: target.clone(),
            action,
            created: Instant::now(),
            summary,
            source,
        })
    }

    /// Plans expire after one minute. Recompute ordinary transfers against
    /// current device stock, pinning the original bag and control revisions.
    /// Return the original plan unchanged on success; consume stale handles.
    pub fn check_utility_plan(
        &self,
        plan: UtilityPlan,
        yaw: f32,
        pitch: f32,
    ) -> Result<UtilityPlan, String> {
        if plan.created.elapsed() >= Duration::from_secs(60) {
            return Err("操作已过期，请重新选择。".into());
        }
        match plan.action {
            UtilityAction::LoadFuel {
                expected_inventory_revision,
                ..
            }
            | UtilityAction::CollectWater {
                expected_inventory_revision,
                ..
            } if self.model.inventory.revision != expected_inventory_revision => {
                return Err("背包已变化，请重新选择。".into());
            }
            _ => {}
        }
        let intent = match plan.action {
            UtilityAction::SetEnabled { enabled } => UtilityIntent::SetEnabled(enabled),
            UtilityAction::LoadFuel { slot, .. } => UtilityIntent::LoadFuel(slot),
            UtilityAction::CollectWater { servings, .. } => UtilityIntent::CollectWater(servings),
            UtilityAction::DiscardFuel { .. } => UtilityIntent::DiscardFuel,
            UtilityAction::DrainWater { .. } => UtilityIntent::DrainWater,
        };
        let live = self.preflight_utility(&plan.target, intent, yaw, pitch)?;
        if !same_action(plan.action, live.action) || live.source != plan.source {
            return Err("设备余量、内能或背包已变化，请重新确认。".into());
        }
        Ok(plan)
    }

    /// Consume the retained plan only on an explicit click. For destructive
    /// actions call this on the second confirmation, never the first click.
    pub fn submit_utility(
        &mut self,
        plan: UtilityPlan,
        yaw: f32,
        pitch: f32,
    ) -> Result<u64, String> {
        let plan = self.check_utility_plan(plan, yaw, pitch)?;
        let request_id = self.send_utility(&plan.target, plan.action, yaw, pitch)?;
        self.utility_status = UtilityStatus::Pending {
            request_id,
            id: plan.id(),
        };
        Ok(request_id)
    }
}

fn drain_amount(value: f64) -> String {
    if value != 0.0 && !(0.001..1_000_000.0).contains(&value) {
        return format!("{value:.2e}");
    }
    format!("{value:.3}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

fn same_action(a: UtilityAction, b: UtilityAction) -> bool {
    match (a, b) {
        (
            UtilityAction::DrainWater {
                expected_moles: am,
                expected_internal_energy_j: aj,
            },
            UtilityAction::DrainWater {
                expected_moles: bm,
                expected_internal_energy_j: bj,
            },
        ) => am.to_bits() == bm.to_bits() && aj.to_bits() == bj.to_bits(),
        _ => a == b,
    }
}
