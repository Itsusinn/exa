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
        if let Some(p) = self.players.get_mut(&id) {
            p.actions.container_error = result.err().map_or_else(String::new, |e| e.to_string());
        }
    }

    fn apply_inventory_command(&mut self, id: u32, command: InventoryCommand) -> Result<()> {
        let p = self.players.get_mut(&id).context("unknown player")?;
        anyhow::ensure!(p.character.hp > 0, "当前无法操作物品栏。");
        if let InventoryCommand::Select { slot } = command {
            anyhow::ensure!((slot as usize) < HOTBAR_SLOTS, "无效快捷栏槽位。");
            p.character.inventory.selected = slot;
            return Ok(());
        }
        let revision = match command {
            InventoryCommand::Move { revision, .. }
            | InventoryCommand::QuickMove { revision, .. } => revision,
            _ => unreachable!(),
        };
        anyhow::ensure!(
            revision == p.character.inventory.revision,
            "物品栏已变化，请重试。"
        );
        let mut updated = p.character.inventory.clone();
        updated.revision = next_revision(revision)?;
        let limit = |slot: u8| {
            p.character
                .inventory
                .slots
                .get(slot as usize)
                .and_then(Option::as_ref)
                .map_or(0, |item| self.registry.stack_limit(&item.item_id))
        };
        let result = match command {
            InventoryCommand::Move {
                from, to, quantity, ..
            } => move_stack(
                limit(from),
                &mut updated,
                from as usize,
                to as usize,
                quantity,
            ),
            InventoryCommand::QuickMove { slot, .. } => {
                quick_move(limit(slot), &mut updated, slot as usize)
            }
            _ => unreachable!(),
        };
        result.map_err(anyhow::Error::msg)?;
        p.interrupt_crafting("背包物品改变，制作中断。");
        p.character.inventory = updated;
        Ok(())
    }

    pub(super) fn pickup_item(&mut self, id: u32, item_index: usize) {
        let p = self.players.get_mut(&id).unwrap();
        /* Verify insertion and ground removal together before emitting the world event.
         * Origin Rust: let Ok(revision) = next_revision(p.inventory.revision) else {
         *     return;
         * };
         * let item = &self.items[item_index];
         * if insert(
         *     self.registry.stack_limit(&item.item_id),
         *     &mut p.inventory.slots,
         *     &InventoryEntry {
         *         instance: item.instance,
         *         item_id: item.item_id.clone(),
         *         quantity: 1,
         *     },
         * ) == 0
         * {
         *     p.container_error = "Inventory full. The item remains on the ground.".into();
         *     return;
         * }
         * p.inventory.revision = revision;
         * p.container_error.clear();
         * let item = self.items.remove(item_index);
         */
        let limit = self.registry.stack_limit(&self.items[item_index].item_id);
        let item = match ownership::pickup(
            &mut p.character.inventory,
            &mut self.items,
            item_index,
            limit,
        ) {
            Err(_) => return,
            Ok(None) => {
                p.actions.container_error = "物品栏已满，物品留在地面。".into();
                return;
            }
            Ok(Some(item)) => item,
        };
        self.ground_removed.push(item.id);
        p.actions.container_error.clear();
        self.note(format!(
            "Player {id} picked up {}.",
            self.registry.display_name(&item.item_id)
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn world() -> VoxelWorld {
        let mut w = VoxelWorld::fixture(1);
        let (tx, _rx) = mpsc::channel(64);
        w.register_player(1, tx).unwrap();
        w
    }

    #[test]
    fn inventory_commands_validate_revisions_and_hotbar_bounds() {
        let mut w = world();
        w.players.get_mut(&1).unwrap().character.inventory.slots[0] = Some(InventoryEntry {
            instance: None,
            item_id: "exa:supplies".into(),
            quantity: 16,
        });
        let command = InventoryCommand::Move {
            revision: 0,
            from: 0,
            to: 9,
            quantity: 8,
        };
        w.apply_inventory_command(1, command.clone()).unwrap();
        let before = w.players[&1].character.inventory.clone();
        assert!(w.apply_inventory_command(1, command).is_err());
        assert_eq!(w.players[&1].character.inventory, before);
        w.apply_inventory_command(1, InventoryCommand::Select { slot: 8 })
            .unwrap();
        assert_eq!(w.players[&1].character.inventory.selected, 8);
        assert!(w
            .apply_inventory_command(1, InventoryCommand::Select { slot: 9 })
            .is_err());
        w.apply_inventory_command(
            1,
            InventoryCommand::QuickMove {
                revision: 1,
                slot: 9,
            },
        )
        .unwrap();
        assert!(w.players[&1].character.inventory.slots[9].is_none());
        assert_eq!(
            w.players[&1].character.inventory.slots[0]
                .as_ref()
                .unwrap()
                .quantity,
            16
        );
        assert_eq!(w.players[&1].character.inventory.selected, 8);
    }

    #[test]
    fn ground_pickup_removes_only_the_accepted_instance_in_place() {
        let mut w = world();
        let mut tool = w.items[0].clone();
        tool.item_id = CROWBAR.into();
        tool.instance = Some(ItemInstance {
            uuid: [17; 16],
            durability: 3,
        });
        tool.id = 75;
        let mut last = w.items[0].clone();
        last.id = 76;
        w.items = vec![w.items[0].clone(), tool.clone(), last];
        let items = w.items.clone();
        w.players.get_mut(&1).unwrap().character.inventory.revision = i64::MAX as u64;
        w.pickup_item(1, 1);
        assert_eq!(w.items, items);
        assert!(w.players[&1].character.inventory.is_empty());
        w.players.get_mut(&1).unwrap().character.inventory.revision -= 1;
        w.pickup_item(1, 1);
        assert_eq!(w.items, [items[0].clone(), items[2].clone()]);
        let bag = &w.players[&1].character.inventory;
        assert_eq!(bag.revision, i64::MAX as u64);
        assert_eq!(
            bag.slots[0],
            Some(InventoryEntry {
                item_id: tool.item_id,
                quantity: 1,
                instance: tool.instance
            })
        );
    }

    #[test]
    fn full_inventory_does_not_delete_ground_item() {
        let mut w = world();
        w.players
            .get_mut(&1)
            .unwrap()
            .character
            .inventory
            .slots
            .fill(Some(InventoryEntry {
                instance: None,
                item_id: "exa:supplies".into(),
                quantity: 64,
            }));
        let items = w.items.clone();
        w.pickup_item(1, 0);
        assert_eq!(w.items, items);
        assert_eq!(w.players[&1].character.inventory.revision, 0);
        w.players.get_mut(&1).unwrap().character.inventory.slots[35] = None;
        w.pickup_item(1, 0);
        assert!(w.items.is_empty());
        assert_eq!(
            w.players[&1].character.inventory.slots[35]
                .as_ref()
                .unwrap()
                .quantity,
            1
        );
        assert_eq!(w.players[&1].character.inventory.revision, 1);
    }
}
