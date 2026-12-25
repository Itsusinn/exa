//! Client-side intents only. Inventory, progression and events come from World3d.
use super::*;
use exa_simulation::crafting::{CraftError, PracticeError, PracticePreview, RecipeRequest};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Requests {
    login: Arc<()>,
    pub(super) last: u64,
    pending: Option<Pending>,
}

struct Pending {
    id: u64,
    start: bool,
}

impl Requests {
    pub(super) fn reset_login(&mut self) {
        self.login = Arc::new(());
        self.pending = None;
        // A second Welcome on the same transport must not recycle a sent ID.
    }
}

/// Keep this handle with the displayed controls, including profession and cancel buttons.
#[derive(Clone, Debug)]
pub struct CraftContext {
    login: Arc<()>,
    player_id: u32,
    generation: u32,
    revision: u64,
    watermark: u64,
}

/// Keep the entire plan until confirmation. Only the ID and exact slot go on the wire.
#[derive(Debug)]
pub struct CraftPlan {
    context: CraftContext,
    recipe_id: String,
    target_slot: Option<u8>,
    target: Option<InventoryEntry>,
    pub preview: PracticePreview,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CraftFailure {
    Unavailable(&'static str),
    Catalog(String),
    Stale,
    Pending,
    Practice(PracticeError),
    Transport(String),
}

impl std::fmt::Display for CraftFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(reason) => f.write_str(reason),
            Self::Catalog(reason) | Self::Transport(reason) => f.write_str(reason),
            Self::Stale => f.write_str("角色、背包或行动已变化，请刷新后重选。"),
            Self::Pending => f.write_str("请等待上次制作请求的回复。"),
            Self::Practice(PracticeError::SkillLocked {
                required_level,
                current_level,
                ..
            }) => write!(
                f,
                "技能等级不足，需要 {required_level} 级，当前 {current_level} 级。"
            ),
            Self::Practice(reason) => f.write_str(match reason {
                PracticeError::UnknownRecipe => "未知配方。",
                PracticeError::Craft(CraftError::MissingMaterial) => "随身材料不足。",
                PracticeError::Craft(CraftError::MissingTool) => "缺少耐久足够的工具。",
                PracticeError::Craft(CraftError::NoSpace) => "背包空间不足。",
                PracticeError::Craft(
                    CraftError::InvalidSlot | CraftError::InvalidTarget | CraftError::TargetChanged,
                ) => "请重新选择目标物品。",
                PracticeError::Craft(CraftError::InvalidDurability) => "修理将超出耐久上限。",
                PracticeError::Craft(CraftError::RevisionExhausted) => "背包版本已达上限。",
                _ => "无法使用当前背包和角色状态制作。",
            }),
        }
    }
}

impl std::error::Error for CraftFailure {}

impl Session {
    pub fn recipe_table(&self) -> Result<&RecipePracticeTable, &str> {
        self.model.recipe_table()
    }

    /// The dead can inspect their progression, but cannot obtain an actionable context.
    pub fn craft_view(&self) -> Option<&CraftView> {
        self.model.craft_view()
    }

    pub fn craft_pending(&self) -> Option<u64> {
        self.craft.pending.as_ref().map(|p| p.id)
    }

    pub(super) fn observe_crafting(&mut self, previous_generation: u32) {
        if previous_generation != 0 && previous_generation != self.life_generation() {
            self.craft = Requests::default();
        }
        let Some(view) = self.model.craft_view() else {
            return;
        };
        // The event may refer to a start older than an already rejected cancellation.
        self.craft.last = self.craft.last.max(view.request_id);
        if self.model.dead()
            || self
                .craft
                .pending
                .as_ref()
                .is_some_and(|p| p.id <= view.request_id)
        {
            self.craft.pending = None;
        }
    }

    pub fn craft_context(&self) -> Result<CraftContext, CraftFailure> {
        use CraftFailure::Unavailable;
        if !self.connected() || !self.model.ready || self.model.player_id == 0 {
            return Err(Unavailable("尚未连接或世界未就绪。"));
        }
        if !matches!(self.model.calendar, Some((GameMode::Survival, _))) {
            return Err(Unavailable("仅生存模式可制作。"));
        }
        if self.model.dead() || self.model.hp <= 0 {
            return Err(Unavailable("角色已死亡。"));
        }
        self.recipe_table()
            .map_err(|error| CraftFailure::Catalog(error.into()))?;
        let view = self
            .craft_view()
            .ok_or(Unavailable("尚未收到角色的制作状态。"))?;
        if self.model.item_registry.is_none()
            || view.progression.generation() != self.life_generation()
        {
            return Err(CraftFailure::Stale);
        }
        Ok(CraftContext {
            login: self.craft.login.clone(),
            player_id: self.model.player_id,
            generation: self.life_generation(),
            revision: self.model.inventory.revision,
            watermark: view.request_id,
        })
    }

    fn check_craft(&self, context: &CraftContext) -> Result<&CraftView, CraftFailure> {
        let now = self.craft_context()?;
        if !Arc::ptr_eq(&now.login, &context.login)
            || now.player_id != context.player_id
            || now.generation != context.generation
            || now.revision != context.revision
            || now.watermark != context.watermark
        {
            return Err(CraftFailure::Stale);
        }
        self.craft_view().ok_or(CraftFailure::Stale)
    }

    pub fn select_profession(
        &mut self,
        context: &CraftContext,
        profession: Profession,
    ) -> Result<u64, CraftFailure> {
        let view = self.check_craft(context)?;
        if view.progression.profession().is_some() || view.active.is_some() {
            return Err(CraftFailure::Unavailable("本代已选择职业或正在制作。"));
        }
        self.send_craft(context, CraftAction::SelectProfession { profession })
    }

    pub fn preflight_craft(
        &self,
        context: &CraftContext,
        recipe_id: &str,
        target_slot: Option<u8>,
    ) -> Result<CraftPlan, CraftFailure> {
        let view = self.check_craft(context)?;
        let owner = self.model.survival.as_ref().ok_or(CraftFailure::Stale)?;
        if view.active.is_some() || owner.needs.rest.is_some() || owner.needs.dressing.is_some() {
            return Err(CraftFailure::Unavailable("请先结束当前行动。"));
        }
        if !self.model.body.grounded {
            return Err(CraftFailure::Unavailable("请落地后再制作。"));
        }
        let preview = RecipeRequest {
            recipe_id,
            target_slot,
            expected_revision: context.revision,
        }
        .preflight_practice(
            context.generation,
            self.model
                .item_registry
                .as_ref()
                .ok_or(CraftFailure::Stale)?,
            self.recipe_table()
                .map_err(|error| CraftFailure::Catalog(error.into()))?,
            &self.model.inventory,
            &view.progression,
        )
        .map_err(CraftFailure::Practice)?;
        Ok(CraftPlan {
            context: context.clone(),
            recipe_id: recipe_id.into(),
            target_slot,
            target: target_slot
                .and_then(|slot| self.model.inventory.slots[usize::from(slot)].clone()),
            preview,
        })
    }

    pub fn start_craft(&mut self, plan: &CraftPlan) -> Result<u64, CraftFailure> {
        let live = self.preflight_craft(&plan.context, &plan.recipe_id, plan.target_slot)?;
        if live.target != plan.target || live.preview != plan.preview {
            return Err(CraftFailure::Stale);
        }
        self.send_craft(
            &plan.context,
            CraftAction::Start {
                recipe_id: live.recipe_id,
                target_slot: live.target_slot,
            },
        )
    }

    pub fn cancel_craft(
        &mut self,
        context: &CraftContext,
        action_id: u64,
    ) -> Result<u64, CraftFailure> {
        let view = self.check_craft(context)?;
        let active = view.active.as_ref().map(|action| action.action_id);
        let queued = self
            .craft
            .pending
            .as_ref()
            .filter(|p| p.start)
            .map(|p| p.id);
        if active.or(queued) != Some(action_id) {
            return Err(CraftFailure::Stale);
        }
        self.send_craft(context, CraftAction::Cancel { action_id })
    }

    pub(super) fn interrupt_craft_for_edit(&mut self) -> Result<(), CraftFailure> {
        // The start may be in the ordered send queue without a snapshot yet.
        let id = match &self.craft.pending {
            Some(p) => p.start.then_some(p.id),
            None => self
                .craft_view()
                .and_then(|v| v.active.as_ref())
                .map(|a| a.action_id),
        };
        if let Some(id) = id {
            self.cancel_craft(&self.craft_context()?, id)?;
        }
        Ok(())
    }

    fn send_craft(
        &mut self,
        context: &CraftContext,
        action: CraftAction,
    ) -> Result<u64, CraftFailure> {
        if let Some(pending) = &self.craft.pending {
            let cancels_start = pending.start
                && matches!(action, CraftAction::Cancel { action_id } if pending.id == action_id);
            if !cancels_start {
                return Err(CraftFailure::Pending);
            }
        }
        let request_id = self
            .craft
            .last
            .max(context.watermark)
            .checked_add(1)
            .filter(|id| *id <= i64::MAX as u64)
            .ok_or(CraftFailure::Unavailable("制作请求编号已用尽，请重连。"))?;
        let start = matches!(action, CraftAction::Start { .. });
        let request = CraftRequest {
            player_id: context.player_id,
            generation: context.generation,
            revision: context.revision,
            request_id,
            action,
        };
        if !request.valid_envelope() {
            return Err(CraftFailure::Stale);
        }
        self.connection
            .transport()
            .ok_or(CraftFailure::Unavailable("连接已断开。"))?
            .send(ClientMessage::Craft(request))
            .map_err(CraftFailure::Transport)?;
        self.craft.last = request_id;
        self.craft.pending = Some(Pending {
            id: request_id,
            start,
        });
        Ok(request_id)
    }
}

#[cfg(test)]
mod tests;
