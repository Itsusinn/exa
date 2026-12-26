//! Server-authoritative, tick-driven survival crafting.
use super::*;
use crate::items::InstanceCheck;
use exa_simulation::crafting::PracticePreview;

mod practice;
mod request;

pub(super) struct Action {
    id: u64,
    generation: u32,
    revision: u64,
    recipe_id: String,
    // Repair and dismantling bind the slot and exact item together.
    target: Option<(u8, InventoryEntry)>,
    remaining_ticks: u16,
    preview: PracticePreview,
}

impl Action {
    fn target_slot(&self) -> Option<u8> {
        self.target.as_ref().map(|(slot, _)| *slot)
    }

    fn view(&self) -> CraftActionView {
        CraftActionView {
            action_id: self.id,
            recipe_id: self.recipe_id.clone(),
            target_slot: self.target_slot(),
            total_ticks: self.preview.duration_ticks,
            remaining_ticks: self.remaining_ticks,
        }
    }

    fn matches(&self, character: &player::Character) -> bool {
        character.life.generation == self.generation
            && character.inventory.revision == self.revision
            && self.target.as_ref().is_none_or(|(slot, item)| {
                character
                    .inventory
                    .slots
                    .get(usize::from(*slot))
                    .and_then(Option::as_ref)
                    == Some(item)
            })
    }
}

impl VoxelWorld {
    /// Query only for the player ID associated with the receiving connection.
    pub fn craft_view(&self, id: u32) -> Option<CraftView> {
        if self.mode != GameMode::Survival {
            return None;
        }
        self.players.get(&id)?.craft_view()
    }
}

impl Player {
    pub(super) fn craft_view(&self) -> Option<CraftView> {
        self.has_craft_profile().then(|| CraftView {
            progression: self.character.progression.clone(),
            active: self.actions.craft().map(Action::view),
            request_id: self.actions.craft_request_id,
            result: self.actions.craft_reply.clone(),
        })
    }

    fn has_craft_profile(&self) -> bool {
        self.profile.uuid.is_some() && !self.connection.tx.is_closed()
    }

    // Events from the running action must never move the request watermark.
    fn reply_to_craft(&mut self, request_id: u64, status: CraftStatus, message: &str) {
        self.actions.craft_reply = Some(CraftResult {
            request_id,
            status,
            message: message.into(),
        });
    }

    pub(super) fn interrupt_crafting(&mut self, reason: &str) {
        if let Some(action) = self.actions.craft() {
            let id = action.id;
            self.actions.timed = None;
            self.reply_to_craft(id, CraftStatus::Interrupted, reason);
        }
    }

    /// Called for a surviving crafter after damage and death resolution.
    /// Only a completed transition changes persistent state.
    pub(super) fn tick_crafting(
        &mut self,
        mut action: Action,
        registry: &ItemRegistry,
        instances: &mut InstanceCheck,
    ) -> bool {
        // The snapshot sender may notice a disconnected peer later in this same tick.
        if !self.has_craft_profile() || !action.matches(&self.character) {
            self.reply_to_craft(
                action.id,
                CraftStatus::Interrupted,
                "状态或目标已变化，制作中断。",
            );
            return false;
        }
        if action.remaining_ticks > 1 {
            action.remaining_ticks -= 1;
            self.actions.timed = Some(TimedAction::Craft(action));
            return false;
        }

        let id = action.id;
        match action.settle(&mut self.character, registry, instances) {
            Ok(()) => {
                self.reply_to_craft(id, CraftStatus::Success, "制作完成。");
                true
            }
            Err(reason) => {
                self.reply_to_craft(id, CraftStatus::Interrupted, reason);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests;
