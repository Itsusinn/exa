use super::*;
use exa_simulation::{
    equipment::Footprint,
    inventory::insert,
    targeting::{target_block, BlockHit},
};

#[cfg(test)]
mod tests;

struct BlockChange {
    position: [i32; 3],
    block: u8,
    chest: ChestChange,
    items: ItemChange,
}

enum ChestChange {
    None,
    Remove,
    Create(u64),
}

enum ItemChange {
    Spend(usize),
    Collect(Vec<Option<InventoryEntry>>),
}

impl VoxelWorld {
    pub fn edit_block(&mut self, id: u32, command: BlockEdit) {
        let result = self.apply_block_edit(id, command);
        self.report_inventory_result(id, result);
    }

    fn apply_block_edit(&mut self, id: u32, c: BlockEdit) -> Result<()> {
        self.admit_block_edit(id, &c)?;
        let player = &self.players[&id];
        let bag = &player.character.inventory;
        let hit = self.edit_target(id, player.character.body.position, bag, &c)?;
        let revision = inventory::next_revision(bag.revision)?;
        let change = if c.place {
            self.plan_placement(bag, &c, hit)?
        } else {
            self.plan_mining(bag, hit.position, c.expected)?
        };
        self.check_frontier_edit(change.position, change.block)?;
        let edit_after = self.next_edit_tick()?;
        self.commit_block_edit(id, change, revision, edit_after);
        Ok(())
    }

    fn admit_block_edit(&mut self, id: u32, c: &BlockEdit) -> Result<()> {
        self.require_external_access(id)?;
        let p = self.players.get_mut(&id).context("unknown player")?;
        p.actions.interrupt_rest();
        p.interrupt_dressing("方块操作打断包扎。");
        p.interrupt_crafting("方块操作打断制作。");
        anyhow::ensure!(
            p.character.hp > 0 && p.actions.open_container.is_none(),
            "当前无法编辑方块。"
        );
        anyhow::ensure!(self.tick >= p.actions.edit_after, "操作过快，请稍后重试。");
        anyhow::ensure!(
            c.inventory_revision == p.character.inventory.revision,
            "物品栏已变化，请重试。"
        );
        Ok(())
    }

    fn edit_target(
        &self,
        id: u32,
        feet: [f32; 3],
        bag: &PlayerInventory,
        c: &BlockEdit,
    ) -> Result<BlockHit> {
        let matches_target = |hit: &BlockHit| {
            hit.position == c.target && self.terrain.get(hit.position) == c.expected
        };
        let visible = self
            .frontier
            .with_interaction(self.mode, id, feet, |view| {
                view.target_block(&self.terrain, feet, c.yaw, c.pitch)
            })
            .context("目标太远或被遮挡。")?;
        if let Some(hit) = visible {
            anyhow::ensure!(matches_target(&hit), "目标方块已变化，请重新瞄准。");
            return Ok(hit);
        }

        // A static hit can explain a protected support behind an obstacle,
        // but only the authoritative view above can authorize an edit.
        if let Some(hit) = target_block(&self.terrain, feet, c.yaw, c.pitch).filter(matches_target)
        {
            self.diagnose_obstruction(bag, c, hit)?;
        }
        anyhow::bail!("目标太远或被遮挡。")
    }

    fn diagnose_obstruction(
        &self,
        bag: &PlayerInventory,
        c: &BlockEdit,
        hit: BlockHit,
    ) -> Result<()> {
        if !c.place {
            return self.check_frontier_edit(hit.position, AIR);
        }
        // Invalid placement details must not override the occlusion message.
        if let Ok((position, block)) = self.placement_candidate(bag, c, hit) {
            if self.terrain.get(position) == AIR {
                self.check_frontier_edit(position, block)?;
            }
        }
        Ok(())
    }

    fn placement_candidate(
        &self,
        bag: &PlayerInventory,
        c: &BlockEdit,
        hit: BlockHit,
    ) -> Result<([i32; 3], u8)> {
        anyhow::ensure!(
            c.slot < HOTBAR_SLOTS as u8 && c.slot == bag.selected,
            "请选择当前快捷栏方块。"
        );
        let item = bag.slots[c.slot as usize]
            .as_ref()
            .context("当前快捷栏为空。")?;
        let block = self
            .registry
            .item_block(&item.item_id)
            .context("当前物品不是可放置方块。")?;
        anyhow::ensure!(item.quantity > 0 && hit.normal != [0; 3], "无法放置方块。");
        let position = std::array::from_fn(|i| hit.position[i] + hit.normal[i]);
        Ok((position, placed_block(block, c.yaw)))
    }

    fn plan_placement(
        &self,
        bag: &PlayerInventory,
        c: &BlockEdit,
        hit: BlockHit,
    ) -> Result<BlockChange> {
        let (position, block) = self.placement_candidate(bag, c, hit)?;
        anyhow::ensure!(
            exa_protocol::valid_voxel(position)
                && position[1] > 0
                && self.terrain.get(position) == AIR
                && !self.equipment_occupies(position),
            "放置位置被占用或超出世界边界。"
        );
        let collides = |feet| exa_simulation::overlaps_block(feet, position, block);
        anyhow::ensure!(
            !self
                .players
                .values()
                .any(|p| p.character.hp > 0 && collides(p.character.body.position))
                && !self
                    .npcs
                    .nearby(position.map(|v| v as f32 + 0.5), 1.)
                    .any(|(_, n)| collides(n.body.position)),
            "不能在玩家或角色身体内放置方块。"
        );
        anyhow::ensure!(
            !self.ground.occupies(Footprint::cell(position)),
            "请先拾取放置位置的物品。"
        );
        let chest = if container_block(block) {
            ChestChange::Create(self.next_chest_revision(position)?)
        } else {
            ChestChange::None
        };
        Ok(BlockChange {
            position,
            block,
            chest,
            items: ItemChange::Spend(c.slot as usize),
        })
    }

    fn plan_mining(
        &self,
        bag: &PlayerInventory,
        position: [i32; 3],
        block: u8,
    ) -> Result<BlockChange> {
        anyhow::ensure!(position[1] > 0, "世界底层不可破坏。");
        let item_id = self
            .registry
            .block_item_id(block)
            .context("该方块不可破坏。")?;
        let chest = if container_block(block) {
            let chest = self.containers.get(&position).context("箱子状态不可用。")?;
            anyhow::ensure!(chest.items.is_empty(), "请先取空容器再破坏。");
            ChestChange::Remove
        } else {
            ChestChange::None
        };
        let mut slots = bag.slots.clone();
        let drop = InventoryEntry {
            instance: None,
            item_id: item_id.into(),
            quantity: 1,
        };
        anyhow::ensure!(
            insert(self.registry.stack_limit(item_id), &mut slots, &drop) == 1,
            "物品栏已满，无法收取方块。"
        );
        Ok(BlockChange {
            position,
            block: AIR,
            chest,
            items: ItemChange::Collect(slots),
        })
    }

    fn next_chest_revision(&self, position: [i32; 3]) -> Result<u64> {
        anyhow::ensure!(!self.containers.contains_key(&position), "箱子位置冲突。");
        let retired = self.retired_chests.get(&position).copied().unwrap_or(0);
        anyhow::ensure!(retired < i64::MAX as u64, "箱子版本已耗尽。");
        Ok(retired + 1)
    }

    fn commit_chest_change(&mut self, position: [i32; 3], change: ChestChange) {
        match change {
            ChestChange::None => {}
            ChestChange::Remove => {
                let previous = self.containers.remove(&position).expect("checked chest");
                self.retired_chests.insert(position, previous.revision);
                for player in self.players.values_mut() {
                    if player.actions.open_container == Some(position) {
                        player.actions.open_container = None;
                        player.actions.container_error = "箱子已被破坏。".into();
                    }
                }
            }
            ChestChange::Create(revision) => {
                self.retired_chests.remove(&position);
                self.containers.insert(
                    position,
                    ContainerSnapshot {
                        position,
                        revision,
                        items: vec![],
                    },
                );
            }
        }
    }

    fn commit_block_edit(&mut self, id: u32, change: BlockChange, revision: u64, edit_after: u64) {
        let position = change.position;
        self.terrain.set(position, change.block);
        self.distant.invalidate([
            position[0].div_euclid(CHUNK_EDGE),
            position[2].div_euclid(CHUNK_EDGE),
        ]);
        self.commit_chest_change(position, change.chest);

        let p = self.players.get_mut(&id).expect("admitted player");
        let bag = &mut p.character.inventory;
        match change.items {
            ItemChange::Spend(slot) => {
                let item = bag.slots[slot].as_mut().expect("checked placement item");
                item.quantity -= 1;
                if item.quantity == 0 {
                    bag.slots[slot] = None;
                }
            }
            ItemChange::Collect(slots) => {
                bag.slots = slots;
                if self.mode == GameMode::Survival {
                    p.character.recovery.mine();
                }
            }
        }
        bag.revision = revision;
        p.actions.edit_after = edit_after;
        self.dirty_chunks.insert(Grid::origin(position));
        p.construction(self.tick);
    }

    pub(super) fn broadcast_terrain(&mut self) {
        let dirty = std::mem::take(&mut self.dirty_chunks);
        if dirty.is_empty() {
            return;
        }
        // Expand only subscribed edits, at most once per broadcast. A lone
        // player takes the original allocation directly into the live queue.
        let mut shared = BTreeMap::new();
        let mut slow = vec![];
        for (&id, p) in &self.players {
            for &origin in &dirty {
                let column = [origin[0] / CHUNK_EDGE, origin[2] / CHUNK_EDGE];
                if !p.view.sent_columns.contains(&column) {
                    continue;
                }
                let message = if self.players.len() == 1 {
                    self.chunk_message(origin)
                } else {
                    shared
                        .entry(origin)
                        .or_insert_with(|| self.chunk_message(origin))
                        .clone()
                };
                if let Err(error) = p.connection.queue_required(message) {
                    slow.push((id, error));
                    break;
                }
            }
        }
        for (id, error) in slow {
            self.delivery_failed(id, error);
        }
    }
}
