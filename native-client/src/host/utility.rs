//! E 检查页的生存操作。检查页决定看哪台设备，Session 决定能否操作。
//! 普通按钮一次点击即预检并提交。损耗按钮第一次只留存原计划，确认才提交。
use super::{inspection::Target, CommandError, Host, Scope};
use crate::input::View;
use exa_client::session::{Session, UtilityIntent, UtilityPlan, UtilityTarget};
pub use exa_protocol::UtilityInventory;
use exa_protocol::{
    CharacterLife, Equipment, EquipmentGeometry, EquipmentKind as Kind, PlayerInventory,
};

mod controls;
mod meters;
#[cfg(test)]
mod tests;

pub use controls::{Action, Confirmation, Controls, Fuel};
pub use exa_client::session::{UtilityHints, UtilityStatus};
pub use meters::Meters;

use controls::{Decision, Review};
use meters::Cache;

const STALE: &str = "设备、背包或操作已变化，请重新选择。";

pub struct Panel<'a> {
    pub target: Target,
    pub meters: Meters<'a>,
    /// 服务端状态优先。近区推断不能证明已供电。
    pub hints: Option<&'a UtilityHints>,
    pub controls: Option<Controls<'a>>,
    pub confirmation: Option<Confirmation<'a>>,
    /// 等待期间所有设备都禁用操作。完成或结果不明只显示在原设备上。
    pub status: Option<&'a UtilityStatus>,
    pub error: Option<&'a str>,
}

fn visible_status(status: &UtilityStatus, device: u64) -> Option<&UtilityStatus> {
    match status {
        UtilityStatus::Pending { .. } => Some(status),
        UtilityStatus::Finished(result) if result.id == device => Some(status),
        UtilityStatus::Superseded { id, .. } if *id == device => Some(status),
        _ => None,
    }
}

// 背包最多 36 格。只在建立一组按钮时复制，之后连同实例、数量逐格比较。
struct Snapshot {
    scope: Scope,
    login: u64,
    player: u32,
    life: Option<CharacterLife>,
    id: u64,
    revision: u64,
    geometry: EquipmentGeometry,
    enabled: bool,
    bag: PlayerInventory,
}

impl Snapshot {
    fn read(s: &Session, scope: Scope, d: &Equipment) -> Self {
        Self {
            scope,
            login: s.generation,
            player: s.model.player_id,
            life: s.model.survival.as_ref().map(|o| o.life),
            id: d.id,
            revision: d.revision,
            geometry: d.geometry(),
            enabled: d.enabled,
            bag: s.model.inventory.clone(),
        }
    }

    fn matches(&self, s: &Session, scope: Scope, d: &Equipment) -> bool {
        self.scope == scope
            && self.login == s.generation
            && self.player == s.model.player_id
            && self.life == s.model.survival.as_ref().map(|o| o.life)
            && self.id == d.id
            && self.revision == d.revision
            && self.geometry == d.geometry()
            && self.enabled == d.enabled
            && self.bag == s.model.inventory
    }
}

struct Active {
    snapshot: Snapshot,
    target: UtilityTarget,
    review: Review<UtilityPlan>,
    fuel: Option<(UtilityInventory, Vec<Fuel>)>,
}

impl Active {
    fn update_fuel(&mut self, s: &Session, view: View, d: &Equipment) -> Result<(), String> {
        let Some(stock @ UtilityInventory::Fuel(_)) = d.utility else {
            return Ok(());
        };
        if self.fuel.as_ref().is_none_or(|(old, _)| *old != stock) {
            let choices = s
                .utility_fuel_choices(&self.target, view.yaw, view.pitch)?
                .into_iter()
                .filter_map(Fuel::read)
                .collect();
            self.fuel = Some((stock, choices));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct State {
    active: Option<Active>,
    error: Option<String>,
    hints: Cache,
    preview: Cache,
}

impl State {
    pub(super) fn close(&mut self) {
        // 已入队请求始终由 Session 追踪，关页只撤销未提交操作。
        self.active = None;
        self.error = None;
    }

    /// 在每次世界更新后和点击前调用。移开再瞄回也不能复活旧按钮。
    pub(super) fn refresh(
        &mut self,
        s: &Session,
        scope: Scope,
        inspected: Option<&Equipment>,
        view: View,
    ) {
        let Some(active) = &mut self.active else {
            return;
        };
        if !inspected.is_some_and(|d| active.snapshot.matches(s, scope, d))
            || matches!(s.utility_status(), UtilityStatus::Pending { .. })
            || !s.utility_target(view.yaw, view.pitch).is_some_and(|t| {
                t.id() == active.target.id() && t.revision() == active.target.revision()
            })
        {
            self.error = active.review.plan().map(|_| STALE.into());
            self.active = None;
            return;
        }
        if let Err(reason) = active
            .review
            .check(|plan| s.check_utility_plan(plan, view.yaw, view.pitch))
        {
            self.error = Some(reason);
        }
    }

    fn panel<'a>(
        &'a mut self,
        s: &'a Session,
        target: Target,
        d: &'a Equipment,
        view: View,
    ) -> Option<Panel<'a>> {
        let scope = target.scope;
        self.refresh(s, scope, Some(d), view);
        if !d.kind.is_utility() && !matches!(d.kind, Kind::Tank | Kind::Pump) {
            return None;
        }
        if self.active.is_none() && !matches!(s.utility_status(), UtilityStatus::Pending { .. }) {
            if let Some(target) = s
                .utility_target(view.yaw, view.pitch)
                .filter(|t| t.id() == d.id && t.revision() == d.revision)
            {
                self.active = Some(Active {
                    snapshot: Snapshot::read(s, scope, d),
                    target,
                    review: Review::default(),
                    fuel: None,
                });
            }
        }
        if let Some(active) = &mut self.active {
            if let Err(reason) = active.update_fuel(s, view, d) {
                self.error = Some(reason);
                self.active = None;
            }
        }
        let active = self.active.as_ref();
        let confirmation = active.and_then(|a| a.review.confirmation());
        let controls = active.filter(|_| confirmation.is_none()).map(|a| {
            let fuel = a.fuel.as_ref().map_or(&[][..], |(_, list)| list.as_slice());
            Controls::new(a.review.version(), d, fuel)
        });
        Some(Panel {
            target,
            meters: Meters::read(s, d),
            hints: self.hints.get(s, d, false),
            controls,
            confirmation,
            status: visible_status(s.utility_status(), d.id),
            error: self.error.as_deref(),
        })
    }

    fn apply(&mut self, s: &mut Session, view: View, action: Action) -> Result<(), String> {
        let active = self.active.as_mut().ok_or(STALE)?;
        let target = &active.target;
        let decision = active.review.click(action, |intent| {
            let plan = s.preflight_utility(target, intent, view.yaw, view.pitch)?;
            if plan.requires_confirmation() != action.reviews_loss() {
                return Err(STALE.into());
            }
            let exact = plan.action();
            Ok((plan, exact))
        });
        match decision {
            Ok(Decision::Local) => Ok(()),
            Ok(Decision::Submit(plan)) => {
                self.active = None;
                s.submit_utility(plan, view.yaw, view.pitch).map(|_| ())
            }
            Err(reason) => {
                self.active = None;
                Err(reason)
            }
        }
    }
}

impl Host {
    pub fn utility_panel(&mut self, view: View) -> Option<Panel<'_>> {
        let Some(target) = self.inspection_target(view) else {
            self.utility.close();
            return None;
        };
        let d = self.session.model.terrain.equipment.get(&target.id)?;
        self.utility.panel(&self.session, target, d, view)
    }

    pub fn utility_preview_hints(&mut self, view: View) -> Option<&UtilityHints> {
        let d = self.industry(view)?.preview?.device;
        self.utility.preview.get(&self.session, &d, true)
    }

    pub(super) fn refresh_utility(&mut self, view: View) {
        if self.utility.active.is_none() {
            return;
        }
        let inspected = self
            .inspection_target(view)
            .and_then(|target| self.session.model.terrain.equipment.get(&target.id));
        self.utility
            .refresh(&self.session, self.scope, inspected, view);
    }

    /// 成功只表示本地确认步骤已处理或请求已排队。实际结果见 utility_status。
    pub(crate) fn apply_utility(&mut self, view: View, action: Action) -> Result<(), CommandError> {
        self.refresh_utility(view);
        // 重验失败保留 Session 的具体原因，例如已满 60 秒。旧点击不能覆盖它。
        if !self
            .utility
            .active
            .as_ref()
            .is_some_and(|active| active.review.accepts(action))
        {
            return Err(CommandError::Stale);
        }
        let result = self.utility.apply(&mut self.session, view, action);
        self.utility.error = None;
        result.map_err(|reason| {
            let stale = reason == STALE;
            self.utility.error = Some(reason);
            if stale {
                CommandError::Stale
            } else {
                CommandError::Unavailable
            }
        })
    }

    pub(crate) fn close_utility(&mut self) {
        self.utility.close();
    }

    /// 关页仍可读取。Session 只按本人请求号与设备编号配对，Superseded 表示结果不明。
    pub fn utility_status(&self) -> &UtilityStatus {
        self.session.utility_status()
    }
}
