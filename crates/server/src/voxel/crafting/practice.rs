//! Preflight captures timing and target identity. Only settlement commits live state.
use super::*;
use exa_simulation::crafting::{CraftError, PracticeError, RecipeRequest};

const TABLE_UNAVAILABLE: &str = "配方表不可用。";

impl Action {
    pub(super) fn prepare(
        id: u64,
        character: &player::Character,
        registry: &ItemRegistry,
        recipe_id: String,
        target_slot: Option<u8>,
    ) -> Result<Self, &'static str> {
        let inventory = &character.inventory;
        let generation = character.life.generation;
        let request = RecipeRequest {
            recipe_id: &recipe_id,
            expected_revision: inventory.revision,
            target_slot,
        };
        let preview = request
            .preflight_practice(
                generation,
                registry,
                crate::recipes::practice_table().map_err(|_| TABLE_UNAVAILABLE)?,
                inventory,
                &character.progression,
            )
            .map_err(practice_message)?;
        let target = request
            .bind_target(inventory)
            .map_err(|e| practice_message(e.into()))?;
        Ok(Self {
            id,
            generation,
            revision: inventory.revision,
            recipe_id,
            target,
            remaining_ticks: preview.duration_ticks,
            preview,
        })
    }

    pub(super) fn settle(
        self,
        character: &mut player::Character,
        registry: &ItemRegistry,
        instances: &mut InstanceCheck,
    ) -> Result<(), &'static str> {
        // Recheck the live bag, including the selected slot, and practice before
        // registering any UUIDs. Both assignments after registration are infallible.
        let request = RecipeRequest {
            recipe_id: &self.recipe_id,
            expected_revision: self.revision,
            target_slot: self.target_slot(),
        };
        let candidate =
            instances.allocate_tool_uuids_then(self.preview.new_tool_uuid_count, |uuids| {
                request
                    .settle_practice(
                        self.generation,
                        registry,
                        crate::recipes::practice_table().map_err(|_| TABLE_UNAVAILABLE)?,
                        &character.inventory,
                        &character.progression,
                        uuids,
                    )
                    .map_err(practice_message)
            })?;
        character.inventory = candidate.inventory;
        character.progression = candidate.progression;
        Ok(())
    }
}

fn practice_message(error: PracticeError) -> &'static str {
    match error {
        PracticeError::UnknownRecipe => "未知配方。",
        PracticeError::SkillLocked { .. } => "相关技能尚未解锁该配方。",
        PracticeError::Craft(CraftError::MissingMaterial) => "随身材料不足。",
        PracticeError::Craft(CraftError::MissingTool) => "缺少耐久足够的工具。",
        PracticeError::Craft(CraftError::NoSpace) => "背包空间不足。",
        PracticeError::Craft(
            CraftError::TargetChanged | CraftError::InvalidTarget | CraftError::InvalidSlot,
        ) => "目标槽位或物品不匹配。",
        PracticeError::Craft(CraftError::InvalidDurability) => "修理将超出耐久上限。",
        PracticeError::Craft(CraftError::RevisionMismatch) => "背包已变化，请重试。",
        PracticeError::Craft(CraftError::RevisionExhausted) => "背包版本已达上限。",
        _ => "配方条件不满足。",
    }
}
