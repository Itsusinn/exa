use super::*;
use exa_simulation::inventory::insert;

enum Change {
    Drink(Needs),
    Use {
        needs: Needs,
        slot: usize,
        remainder: Option<InventoryEntry>,
        revision: u64,
    },
    Claim(PlayerInventory),
    Forage {
        bag: PlayerInventory,
        patch: [i32; 2],
    },
}

impl VoxelWorld {
    pub(super) fn apply_needs(&mut self, id: u32, r: NeedsRequest) -> Result<String> {
        anyhow::ensure!(
            !self.driver_blocks_needs(id, &r.action),
            commands::driver::DISMOUNT
        );
        let p = self.players.get_mut(&id).unwrap();
        let (change, feedback) = match r.action {
            // Timed actions own their checks and do not consume anything on start.
            NeedsAction::Bandage {
                part,
                slot,
                item_id,
            } => {
                return p.start_dressing(r.request_id, r.revision, part, slot, &item_id);
            }
            NeedsAction::CancelBandage { action_id } => {
                anyhow::ensure!(
                    p.actions
                        .dressing
                        .is_some_and(|d| d.view.action_id == action_id),
                    "该次包扎已结束。"
                );
                p.actions.dressing = None;
                return Ok("已取消包扎，未消耗绷带。".into());
            }
            NeedsAction::StartRest => return p.start_rest(r.request_id),
            NeedsAction::CancelRest { action_id } => return p.cancel_rest(action_id),
            _ if r.revision != p.character.inventory.revision => {
                anyhow::bail!("背包已变化，请重试。");
            }
            NeedsAction::Use { slot, item_id } => self.plan_use(id, slot as usize, item_id),
            NeedsAction::Claim => self.plan_claim(id),
            NeedsAction::Gather {
                target,
                expected,
                yaw,
                pitch,
            } => self.plan_gather(id, target, expected, yaw, pitch),
        }?;
        self.commit_needs(id, change);
        Ok(feedback)
    }

    fn plan_use(&self, id: u32, slot: usize, item_id: String) -> Result<(Change, String)> {
        let character = &self.players[&id].character;
        let item = character
            .inventory
            .slots
            .get(slot)
            .context("无效槽位。")?
            .as_ref()
            .filter(|s| s.item_id == item_id && s.instance.is_none() && s.quantity > 0)
            .context("物品已变化。")?;
        let def = self.registry.get(&item_id).context("未知物品。")?;
        let mut needs = character.needs;
        needs.restore(def.effect.context("请选中食物或饮用水。")?)?;
        let change = Change::Use {
            needs,
            slot,
            remainder: (item.quantity > 1).then(|| InventoryEntry {
                item_id,
                quantity: item.quantity - 1,
                instance: None,
            }),
            revision: inventory::next_revision(character.inventory.revision)?,
        };
        Ok((change, format!("已使用 {}", def.name)))
    }

    fn plan_claim(&self, id: u32) -> Result<(Change, String)> {
        let p = &self.players[&id];
        anyhow::ensure!(self.in_claim_range(p), "请回出生区领取（/spawn）。");
        let wait = self.claim_wait(p);
        anyhow::ensure!(wait == 0, "还需 {wait} 秒才能领取。");

        let mut bag = p.character.inventory.clone();
        for supply in &self.gameplay.claim {
            self.add_supply(&mut bag, &supply.item, supply.quantity)?;
        }
        bag.revision = inventory::next_revision(bag.revision)?;
        Ok((
            Change::Claim(bag),
            self.gameplay.claim_message(self.registry),
        ))
    }

    fn plan_gather(
        &self,
        id: u32,
        target: [i32; 3],
        expected: u8,
        yaw: f32,
        pitch: f32,
    ) -> Result<(Change, String)> {
        let p = &self.players[&id];
        let position = p.character.body.position;
        let hit = self
            .frontier
            .with_interaction(self.mode, id, position, |view| {
                view.gather_target(&self.terrain, position, yaw, pitch)
            })
            .flatten();
        anyhow::ensure!(
            hit == Some((target, expected)),
            "目标已变化、被遮挡或过远。"
        );
        if expected == WATER {
            let mut needs = p.character.needs;
            needs.restore(UseEffect::Water(FULL))?;
            return Ok((Change::Drink(needs), "已从水面饮水。".into()));
        }

        let patch = [target[0].div_euclid(8), target[2].div_euclid(8)];
        let wait = self.forage_wait(p).max(remaining(
            self.clock,
            self.survival.patches.get(&patch).copied(),
            self.gameplay.forage_region_ticks,
        ));
        anyhow::ensure!(
            wait == 0,
            "此处还需等待 {wait} 秒才能{}。",
            self.gameplay.forage_action(self.registry)
        );

        let item = &self.gameplay.forage_item;
        let quantity = self.gameplay.forage_quantity;
        let mut bag = p.character.inventory.clone();
        self.add_supply(&mut bag, item, quantity)?;
        let name = &self.registry.get(item).context("未知采集物品。")?.name;
        bag.revision = inventory::next_revision(bag.revision)?;
        let feedback = if item == BERRIES && quantity == 1 {
            "采得一份野果。".into()
        } else {
            format!("采得{quantity}份{name}。")
        };
        Ok((Change::Forage { bag, patch }, feedback))
    }

    fn add_supply(&self, bag: &mut PlayerInventory, item: &str, quantity: u32) -> Result<()> {
        let added = insert(
            self.registry.stack_limit(item),
            &mut bag.slots,
            &stack(item, quantity),
        );
        anyhow::ensure!(added == quantity, "背包空间不足。");
        Ok(())
    }

    fn commit_needs(&mut self, id: u32, change: Change) {
        let p = self.players.get_mut(&id).unwrap();
        match change {
            Change::Drink(needs) => p.character.needs = needs,
            Change::Use {
                needs,
                slot,
                remainder,
                revision,
            } => {
                p.character.needs = needs;
                p.character.inventory.slots[slot] = remainder;
                p.character.inventory.revision = revision;
            }
            Change::Claim(bag) => {
                p.character.inventory = bag;
                p.profile.cooldowns.claimed = Some(self.clock);
            }
            Change::Forage { bag, patch } => {
                p.character.inventory = bag;
                p.profile.cooldowns.foraged = Some(self.clock);
                self.survival.patches.retain(|_, t| {
                    remaining(self.clock, Some(*t), self.gameplay.forage_region_ticks) > 0
                });
                self.survival.patches.insert(patch, self.clock);
            }
        }
        self.survival_dirty = true;
    }
}
