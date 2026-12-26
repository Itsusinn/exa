use super::*;
use exa_simulation::inventory::{move_stack, quick_move};

pub(super) fn next_revision(revision: u64) -> Result<u64> {
    revision
        .checked_add(1)
        .filter(|r| *r <= i64::MAX as u64)
        .context("inventory revision exhausted")
}

impl VoxelWorld {
    pub fn inventory_command(&mut self, id: u32, command: InventoryCommand) {
        let result = self.apply_inventory_command(id, command);
        self.report_inventory_result(id, result);
    }

    fn apply_inventory_command(&mut self, id: u32, command: InventoryCommand) -> Result<()> {
        let p = self.players.get_mut(&id).context("unknown player")?;
        anyhow::ensure!(p.character.hp > 0, "当前无法操作物品栏。");
        let bag = &mut p.character.inventory;
        let (revision, from, destination) = match command {
            InventoryCommand::Select { slot } => {
                anyhow::ensure!((slot as usize) < HOTBAR_SLOTS, "无效快捷栏槽位。");
                bag.selected = slot;
                return Ok(());
            }
            InventoryCommand::Move {
                revision,
                from,
                to,
                quantity,
            } => (revision, from, Some((to, quantity))),
            InventoryCommand::QuickMove { revision, slot } => (revision, slot, None),
        };

        anyhow::ensure!(revision == bag.revision, "物品栏已变化，请重试。");
        let next = next_revision(revision)?;
        let from = usize::from(from);
        let limit = bag
            .slots
            .get(from)
            .and_then(Option::as_ref)
            .map_or(0, |item| self.registry.stack_limit(&item.item_id));

        // Both slot operations preserve the bag on error. Only success consumes a revision.
        match destination {
            Some((to, quantity)) => move_stack(limit, bag, from, usize::from(to), quantity),
            None => quick_move(limit, bag, from),
        }
        .map_err(anyhow::Error::msg)?;
        bag.revision = next;
        p.interrupt_crafting("背包物品改变，制作中断。");
        Ok(())
    }

    pub(super) fn pickup_item(&mut self, id: u32, item_index: usize) {
        let p = self.players.get_mut(&id).unwrap();
        let Some(ground_item) = self.ground.get(item_index) else {
            return;
        };
        let limit = self.registry.stack_limit(&ground_item.item_id);
        let item = match self
            .ground
            .pickup(&mut p.character.inventory, item_index, limit)
        {
            Err(_) => return,
            Ok(None) => {
                p.actions.container_error = "物品栏已满，物品留在地面。".into();
                return;
            }
            Ok(Some(item)) => item,
        };
        p.actions.container_error.clear();
        self.note(format!(
            "Player {id} picked up {}.",
            self.registry.display_name(&item.item_id)
        ));
    }
}

#[cfg(test)]
mod tests;
