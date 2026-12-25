//! Server-authoritative, tick-driven survival crafting.
use super::*;
use crate::items::InstanceCheck;
use exa_simulation::crafting::{CraftError, PracticeError, PracticePreview, RecipeRequest};

pub(super) struct Action {
    id: u64,
    generation: u32,
    revision: u64,
    recipe_id: String,
    target_slot: Option<u8>,
    target: Option<InventoryEntry>,
    remaining_ticks: u16,
    preview: PracticePreview,
}

impl Action {
    fn view(&self) -> CraftActionView {
        CraftActionView {
            action_id: self.id,
            recipe_id: self.recipe_id.clone(),
            target_slot: self.target_slot,
            total_ticks: self.preview.duration_ticks,
            remaining_ticks: self.remaining_ticks,
        }
    }

    fn matches(&self, player: &Player) -> bool {
        player.character.life.generation == self.generation
            && player.character.inventory.revision == self.revision
            && self.target_slot.is_none_or(|slot| {
                player.character.inventory.slots.get(usize::from(slot)) == Some(&self.target)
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
        if !player.has_craft_profile() || request.request_id <= player.actions.craft_request_id {
            return;
        }
        player.actions.craft_request_id = request.request_id;
        let (status, message) = if request.revision != player.character.inventory.revision {
            (CraftStatus::Rejected, "背包已变化，请重试。")
        } else {
            match request.action {
                CraftAction::SelectProfession { profession } => {
                    if player.actions.craft_action.is_some() {
                        (CraftStatus::Rejected, "制作期间不能更换职业。")
                    } else if player.character.progression.select_profession(profession) {
                        self.survival_dirty = true;
                        (CraftStatus::Success, "职业已选定，本代不能更换。")
                    } else {
                        (CraftStatus::Rejected, "本代职业已经选择。")
                    }
                }
                CraftAction::Cancel { action_id } => {
                    if player
                        .actions
                        .craft_action
                        .as_ref()
                        .is_some_and(|a| a.id == action_id)
                    {
                        player.actions.craft_action = None;
                        (CraftStatus::Interrupted, "已取消制作，材料未消耗。")
                    } else {
                        (CraftStatus::Rejected, "该次制作已结束。")
                    }
                }
                CraftAction::Start { .. } if self.frontier.fleet.driven_by(id).is_some() => {
                    (CraftStatus::Rejected, commands::driver::DISMOUNT)
                }
                CraftAction::Start {
                    recipe_id,
                    target_slot,
                } => match player.start_crafting(self.registry, recipe_id, target_slot) {
                    Ok(()) => (CraftStatus::Success, "开始制作。"),
                    Err(reason) => (CraftStatus::Rejected, reason),
                },
            }
        };
        player.actions.craft_reply = Some(CraftResult {
            request_id: request.request_id,
            status,
            message: message.into(),
        });
    }
}

impl Player {
    pub(super) fn craft_view(&self) -> Option<CraftView> {
        self.has_craft_profile().then(|| CraftView {
            progression: self.character.progression.clone(),
            active: self.actions.craft_action.as_ref().map(Action::view),
            request_id: self.actions.craft_request_id,
            result: self.actions.craft_reply.clone(),
        })
    }

    fn has_craft_profile(&self) -> bool {
        self.profile.uuid.is_some() && !self.connection.tx.is_closed()
    }

    fn start_crafting(
        &mut self,
        registry: &ItemRegistry,
        recipe_id: String,
        target_slot: Option<u8>,
    ) -> Result<(), &'static str> {
        // RecipeRegistry accepts at most 64 bytes. All other ID checks are implicit in lookup.
        if recipe_id.len() > 64 {
            return Err("配方编号过长。");
        }
        if self.actions.craft_action.is_some() {
            return Err("已有制作正在进行。");
        }
        if self.actions.rest.is_some() || self.actions.dressing.is_some() {
            return Err("短休或包扎期间不能制作。");
        }
        if !self.character.body.grounded {
            return Err("请落地后再制作。");
        }
        let table = crate::recipes::practice_table().map_err(|_| "配方表不可用。")?;
        let preview = RecipeRequest {
            recipe_id: &recipe_id,
            expected_revision: self.character.inventory.revision,
            target_slot,
        }
        .preflight_practice(
            self.character.life.generation,
            registry,
            table,
            &self.character.inventory,
            &self.character.progression,
        )
        .map_err(practice_message)?;
        self.actions.craft_action = Some(Action {
            id: self.actions.craft_request_id,
            generation: self.character.life.generation,
            revision: self.character.inventory.revision,
            recipe_id,
            target_slot,
            target: target_slot
                .and_then(|slot| self.character.inventory.slots[usize::from(slot)].clone()),
            remaining_ticks: preview.duration_ticks,
            preview,
        });
        Ok(())
    }

    pub(super) fn interrupt_crafting(&mut self, reason: &str) {
        if let Some(action) = self.actions.craft_action.take() {
            self.actions.craft_reply = Some(CraftResult {
                request_id: action.id,
                status: CraftStatus::Interrupted,
                message: reason.into(),
            });
        }
    }

    /// Called once for each surviving player after damage and death resolution.
    /// Only a completed transition changes persistent state.
    pub(super) fn tick_crafting(
        &mut self,
        registry: &ItemRegistry,
        instances: &mut InstanceCheck,
    ) -> bool {
        let Some(action) = &self.actions.craft_action else {
            return false;
        };
        // The snapshot sender may notice a disconnected peer later in this same tick.
        if !self.has_craft_profile() || !action.matches(self) {
            self.interrupt_crafting("状态或目标已变化，制作中断。");
            return false;
        }
        let action = self.actions.craft_action.as_mut().unwrap();
        action.remaining_ticks -= 1;
        if action.remaining_ticks > 0 {
            return false;
        }

        // Re-evaluate the live bag (including its current selection) before publishing
        // either the new UUIDs or the candidate. A failed settlement reserves nothing.
        let action = self.actions.craft_action.take().unwrap();
        let request = RecipeRequest {
            recipe_id: &action.recipe_id,
            expected_revision: action.revision,
            target_slot: action.target_slot,
        };
        let result =
            instances.allocate_tool_uuids_then(action.preview.new_tool_uuid_count, |uuids| {
                request
                    .settle_practice(
                        action.generation,
                        registry,
                        crate::recipes::practice_table().map_err(|_| "配方表不可用。")?,
                        &self.character.inventory,
                        &self.character.progression,
                        uuids,
                    )
                    .map_err(practice_message)
            });
        let (status, message) = match result {
            Ok(candidate) => {
                self.character.inventory = candidate.inventory;
                self.character.progression = candidate.progression;
                (CraftStatus::Success, "制作完成。")
            }
            Err(reason) => (CraftStatus::Interrupted, reason),
        };
        self.actions.craft_reply = Some(CraftResult {
            request_id: action.id,
            status,
            message: message.into(),
        });
        status == CraftStatus::Success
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

#[cfg(test)]
mod tests;

#[test]
fn survival_catalog_and_owner_snapshots_fit_the_wire_and_settle_together() {
    fn roundtrip(message: &ServerMessage) -> usize {
        let bytes = rmp_serde::to_vec(message).unwrap();
        assert!(bytes.len() <= exa_codec::frame::MAX_BODY);
        assert_eq!(
            &rmp_serde::from_slice::<ServerMessage>(&bytes).unwrap(),
            message
        );
        bytes.len()
    }

    let mut world = VoxelWorld::fixture(83);
    world.mode = GameMode::Survival;
    world.npcs.clear();
    world.ground.items_for_test_mut().clear();
    let table = crate::recipes::practice_table().unwrap();
    let catalog_bytes = roundtrip(&ServerMessage::RecipeCatalog(table.into()));
    let (tx, mut rx) = mpsc::channel(128);
    world
        .register_profile(1, [1; 16], "Alice".into(), tx)
        .unwrap();
    world.players.get_mut(&1).unwrap().character.inventory.slots[9] = Some(InventoryEntry {
        item_id: "exa:wood".into(),
        quantity: 1,
        instance: None,
    });
    let mut next = |world: &mut VoxelWorld| {
        world.tick();
        loop {
            let message = rx.try_recv().unwrap();
            if let ServerMessage::World3d(world_frame) = &message {
                let snapshot = &world_frame.snapshot;
                let bytes = roundtrip(&message);
                assert_eq!(snapshot.inventory, world.players[&1].character.inventory);
                return (
                    snapshot.survival.as_ref().unwrap().craft.clone().unwrap(),
                    bytes,
                );
            }
        }
    };
    let (idle, idle_bytes) = next(&mut world);
    assert_eq!(idle, world.craft_view(1).unwrap());
    assert!(idle.active.is_none());
    let revision = world.players[&1].character.inventory.revision;
    world.craft_request(
        1,
        CraftRequest {
            player_id: 1,
            generation: 1,
            request_id: 1,
            revision,
            action: CraftAction::Start {
                recipe_id: "exa:plank_from_oak_log".into(),
                target_slot: None,
            },
        },
    );
    let (busy, active_bytes) = next(&mut world);
    assert_eq!(busy, world.craft_view(1).unwrap());
    assert_eq!(world.players[&1].character.inventory.revision, revision);
    let remaining = busy.active.unwrap().remaining_ticks;
    assert_eq!(remaining, 59);
    world.craft_request(
        1,
        CraftRequest {
            player_id: 1,
            generation: 1,
            request_id: 2,
            revision,
            action: CraftAction::Cancel { action_id: 2 },
        },
    );
    for _ in 1..remaining {
        assert!(next(&mut world).0.active.is_some());
    }
    let (done, _) = next(&mut world);
    assert_eq!(done.request_id, 2);
    let result = done.result.unwrap();
    assert_eq!(
        (result.request_id, result.status),
        (1, CraftStatus::Success)
    );
    assert_eq!(done.progression.experience(Skill::Carpentry), 2);
    assert_eq!(world.players[&1].character.inventory.revision, revision + 1);
    world.players.get_mut(&1).unwrap().character.death_cause = Some(DeathCause::Combat);
    world.end_life(1);
    let (dead, dead_bytes) = next(&mut world);
    assert_eq!(dead.progression, done.progression);
    assert!(dead.active.is_none() && dead.result.is_none());
    println!("RecipeCatalog={catalog_bytes} World3d idle={idle_bytes} active={active_bytes} dead={dead_bytes} bytes");
}
