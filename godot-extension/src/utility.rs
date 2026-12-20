//! One displayed control set and one original plan per bridge. Polling the
//! panel must never replace a confirmation or reset its lifetime.
mod hints;

use super::{equipment::equipment_kind_id, GameBridge};
use exa_client::session::{Session, UtilityIntent, UtilityPlan, UtilityStatus, UtilityTarget};
use exa_protocol::{EquipmentKind, PlayerInput, UtilityAction, UtilityInventory, INVENTORY_SLOTS};
use godot::{builtin::VariantType, prelude::*};
use std::sync::atomic::{AtomicI64, Ordering};

const STALE: &str = "设备操作已失效，请重新选择。";
const EXHAUSTED: &str = "操作编号已用尽，请重新启动游戏。";

fn ticket() -> Option<i64> {
    static NEXT: AtomicI64 = AtomicI64::new(1);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .ok()
}

fn integer(value: &Variant) -> Option<i64> {
    (value.get_type() == VariantType::INT)
        .then(|| value.try_to().ok())
        .flatten()
}

fn valid_view(yaw: f32, pitch: f32) -> bool {
    PlayerInput {
        yaw,
        pitch,
        ..Default::default()
    }
    .valid()
}

fn reject(reason: &str) -> VarDictionary {
    vdict! { "ok"=>false, "queued"=>false, "reason"=>reason }
}

fn intent(action: &Variant, argument: &Variant) -> Option<UtilityIntent> {
    let name = action.try_to::<GString>().ok()?;
    let arg = integer(argument)?;
    Some(match (name.to_string().as_str(), arg) {
        ("enable", 0 | 1) => UtilityIntent::SetEnabled(arg == 1),
        ("load", _) if (0..INVENTORY_SLOTS as i64).contains(&arg) => {
            UtilityIntent::LoadFuel(u8::try_from(arg).ok()?)
        }
        ("collect", 1..=64) => UtilityIntent::CollectWater(u32::try_from(arg).ok()?),
        ("discard", 0) => UtilityIntent::DiscardFuel,
        ("drain", 0) => UtilityIntent::DrainWater,
        _ => return None,
    })
}

struct Panel {
    ticket: i64,
    target: UtilityTarget,
    inventory: u64,
}

#[derive(Default)]
pub(super) struct Utility {
    panel: Option<Panel>,
    plan: Option<(i64, UtilityPlan)>,
    invalidated: String,
    hints: hints::Cache,
    preview: hints::Cache,
}

impl Utility {
    pub(super) fn refresh(&mut self, session: &Session, yaw: f32, pitch: f32) {
        let Some(panel) = &self.panel else { return };
        let current = valid_view(yaw, pitch)
            .then(|| session.utility_target(yaw, pitch))
            .flatten();
        if let Some((ticket, plan)) = self.plan.take() {
            match session.check_utility_plan(plan, yaw, pitch) {
                Ok(original) => self.plan = Some((ticket, original)),
                Err(reason) => self.invalidated = reason,
            }
        }
        if !current
            .is_some_and(|d| d.id() == panel.target.id() && d.revision() == panel.target.revision())
            || panel.inventory != session.model.inventory.revision
        {
            self.panel = None;
            if self.plan.take().is_some() {
                self.invalidated = STALE.into();
            }
        }
    }
}

fn choice(session: &Session, plan: &UtilityPlan) -> Option<Variant> {
    let UtilityAction::LoadFuel { slot, .. } = plan.action() else {
        return None;
    };
    let item = plan.fuel_source()?;
    // D1 supplies the exact added mJ in the label. Never parse that text
    // back into an action or maintain a second set of fuel constants.
    Some(
        vdict! { "slot"=>i64::from(slot), "name"=>session.model.item_label(&item.item_id),
        "item_id"=>item.item_id.as_str(), "quantity"=>i64::from(item.quantity),
        "summary"=>plan.summary() }
        .to_variant(),
    )
}

#[godot_api(secondary)]
impl GameBridge {
    #[func]
    fn utility_panel(&mut self, yaw: f32, pitch: f32) -> VarDictionary {
        let s = &self.session;
        let u = &mut self.utility;
        u.refresh(s, yaw, pitch);
        let Some(device) = valid_view(yaw, pitch)
            .then(|| s.equipment_target(yaw, pitch))
            .flatten()
        else {
            return reject("请瞄准附近的设备。");
        };
        let hints = u.hints.get(s, device, false);
        let mut out = vdict! { "ok"=>false, "panel"=>0i64, "id"=>device.id as i64,
        "kind"=>equipment_kind_id(device.kind), "enabled"=>device.enabled, "hints"=>&hints,
        "choices"=>&VarArray::new(), "reason"=>"当前设备只读或不支持生存操作。" };
        match device.utility {
            Some(UtilityInventory::Fuel(mj)) => out.set("fuel_mj", mj as i64),
            Some(UtilityInventory::DrinkingWater(n)) => out.set("drinking_water", i64::from(n)),
            None => {}
        }
        if matches!(s.utility_status(), UtilityStatus::Pending { .. }) {
            out.set("reason", "请等待上次设备操作的回复。");
            return out;
        }
        if u.panel.is_none() {
            let Some(target) = s.utility_target(yaw, pitch) else {
                return out;
            };
            let Some(ticket) = ticket() else {
                return reject(EXHAUSTED);
            };
            u.panel = Some(Panel {
                ticket,
                target,
                inventory: s.model.inventory.revision,
            });
        }
        let Some(panel) = &u.panel else { return out };
        if device.kind == EquipmentKind::Generator {
            match s.utility_fuel_choices(&panel.target, yaw, pitch) {
                Ok(plans) => {
                    let choices: VarArray =
                        plans.iter().filter_map(|plan| choice(s, plan)).collect();
                    out.set("choices", &choices);
                }
                Err(reason) => {
                    out.set("reason", reason);
                    return out;
                }
            }
        }
        out.set("panel", panel.ticket);
        out.set("ok", true);
        out.set("reason", "");
        out
    }

    #[func]
    fn utility_prepare(
        &mut self,
        panel: Variant,
        action: Variant,
        argument: Variant,
        yaw: f32,
        pitch: f32,
    ) -> VarDictionary {
        self.utility_cancel();
        self.utility.refresh(&self.session, yaw, pitch);
        let Some(active) = self
            .utility
            .panel
            .as_ref()
            .filter(|p| integer(&panel) == Some(p.ticket))
        else {
            return reject(STALE);
        };
        let Some(intent) = intent(&action, &argument) else {
            return reject("操作或参数无效，燃料槽位为 0–35，领取份数为 1–64。");
        };
        let plan = match self
            .session
            .preflight_utility(&active.target, intent, yaw, pitch)
        {
            Ok(plan) => plan,
            Err(reason) => return reject(&reason),
        };
        let Some(ticket) = ticket() else {
            return reject(EXHAUSTED);
        };
        let result = vdict! { "ok"=>true, "queued"=>false, "ticket"=>ticket, "id"=>plan.id() as i64,
        "confirmation"=>plan.requires_confirmation(), "summary"=>plan.summary(), "reason"=>"" };
        self.utility.plan = Some((ticket, plan));
        result
    }

    #[func]
    fn utility_submit(&mut self, ticket: Variant, yaw: f32, pitch: f32) -> VarDictionary {
        self.send_plan(ticket, yaw, pitch, false)
    }

    #[func]
    fn utility_confirm(&mut self, ticket: Variant, yaw: f32, pitch: f32) -> VarDictionary {
        self.send_plan(ticket, yaw, pitch, true)
    }

    fn send_plan(&mut self, ticket: Variant, yaw: f32, pitch: f32, confirm: bool) -> VarDictionary {
        self.utility.refresh(&self.session, yaw, pitch);
        let Some((number, plan)) = self.utility.plan.take() else {
            return reject(if self.utility.invalidated.is_empty() {
                STALE
            } else {
                &self.utility.invalidated
            });
        };
        if integer(&ticket) != Some(number) || plan.requires_confirmation() != confirm {
            return reject(STALE);
        }
        let id = plan.id();
        self.utility.panel = None;
        match self.session.submit_utility(plan, yaw, pitch) {
            Ok(request) => vdict! { "ok"=>true,"queued"=>true,"request_id"=>request as i64,
            "id"=>id as i64, "reason"=>"", "message"=>"已入队，等待服务端确认。" },
            Err(reason) => reject(&reason),
        }
    }

    #[func]
    fn utility_cancel(&mut self) {
        self.utility.plan = None;
        self.utility.invalidated.clear();
    }

    #[func]
    pub(super) fn utility_close(&mut self) {
        self.utility_cancel();
        self.utility.panel = None;
    }

    #[func]
    fn utility_status(&self) -> VarDictionary {
        let (state, request, id, message) = match self.session.utility_status() {
            UtilityStatus::Idle => ("idle", 0, 0, ""),
            UtilityStatus::Pending { request_id, id } => {
                ("pending", *request_id, *id, "等待服务端确认。")
            }
            UtilityStatus::Finished(result) => (
                "finished",
                result.request_id,
                result.id,
                result.message.as_str(),
            ),
            UtilityStatus::Superseded { request_id, id } => (
                "superseded",
                *request_id,
                *id,
                "已有更新回执，本次结果未知。",
            ),
        };
        let mut result = vdict! { "state"=>state, "request_id"=>request as i64,"id"=>id as i64,
        "message"=>message, "ticket"=>self.utility.plan.as_ref().map_or(0, |p| p.0),
        "invalidated"=>self.utility.invalidated.as_str() };
        if let UtilityStatus::Finished(receipt) = self.session.utility_status() {
            result.set("success", receipt.success);
        }
        result
    }

    #[func]
    fn utility_preview_hints(&mut self, yaw: f32, pitch: f32) -> VarDictionary {
        if !valid_view(yaw, pitch) {
            return VarDictionary::new();
        }
        let Some((candidate, _)) = self.session.equipment_preview(yaw, pitch) else {
            return VarDictionary::new();
        };
        self.utility.preview.get(&self.session, &candidate, true)
    }
}
