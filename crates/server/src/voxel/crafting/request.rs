//! Envelope failures are silent. Every admitted request gets exactly one immediate reply.
use super::*;

enum Applied {
    ProfessionSelected,
    Cancelled,
    Started,
}

impl VoxelWorld {
    /// The server supplies id from the connection, independently of request.player_id.
    pub fn craft_request(&mut self, id: u32, request: CraftRequest) {
        if request.player_id != id
            || self.mode != GameMode::Survival
            || !request.valid_envelope()
            || !self.matches_life(id, request.generation)
        {
            return;
        }
        let player = self.players.get_mut(&id).expect("matched an online life");
        let request_id = request.request_id;
        if !player.has_craft_profile() || request_id <= player.actions.craft_request_id {
            return;
        }

        // A rejected request still advances the watermark of this connection and life.
        player.actions.craft_request_id = request_id;
        let driving = self.frontier.fleet.driven_by(id).is_some();
        let (status, message) = match player.apply_craft_request(request, self.registry, driving) {
            Ok(Applied::ProfessionSelected) => {
                self.survival_dirty = true;
                (CraftStatus::Success, "职业已选定，本代不能更换。")
            }
            Ok(Applied::Cancelled) => (CraftStatus::Interrupted, "已取消制作，材料未消耗。"),
            Ok(Applied::Started) => (CraftStatus::Success, "开始制作。"),
            Err(reason) => (CraftStatus::Rejected, reason),
        };
        player.reply_to_craft(request_id, status, message);
    }
}

impl Player {
    fn apply_craft_request(
        &mut self,
        request: CraftRequest,
        registry: &ItemRegistry,
        driving: bool,
    ) -> Result<Applied, &'static str> {
        if request.revision != self.character.inventory.revision {
            return Err("背包已变化，请重试。");
        }
        match request.action {
            CraftAction::SelectProfession { profession } => {
                if self.actions.craft().is_some() {
                    return Err("制作期间不能更换职业。");
                }
                if !self.character.progression.select_profession(profession) {
                    return Err("本代职业已经选择。");
                }
                Ok(Applied::ProfessionSelected)
            }
            CraftAction::Cancel { action_id } => {
                if self
                    .actions
                    .craft()
                    .is_none_or(|action| action.id != action_id)
                {
                    return Err("该次制作已结束。");
                }
                self.actions.timed = None;
                Ok(Applied::Cancelled)
            }
            CraftAction::Start {
                recipe_id,
                target_slot,
            } => {
                if driving {
                    return Err(commands::driver::DISMOUNT);
                }
                // Other recipe ID checks are implicit in lookup.
                if recipe_id.len() > 64 {
                    return Err("配方编号过长。");
                }
                match self.actions.timed {
                    Some(TimedAction::Craft(_)) => return Err("已有制作正在进行。"),
                    Some(TimedAction::Rest(_) | TimedAction::Dressing(_)) => {
                        return Err("短休或包扎期间不能制作。");
                    }
                    None => {}
                }
                if !self.character.body.grounded {
                    return Err("请落地后再制作。");
                }
                let action = Action::prepare(
                    request.request_id,
                    &self.character,
                    registry,
                    recipe_id,
                    target_slot,
                )?;
                self.actions.timed = Some(TimedAction::Craft(action));
                Ok(Applied::Started)
            }
        }
    }
}
