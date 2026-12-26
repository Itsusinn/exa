use super::*;

pub(super) fn empty_containers(map: &Grid) -> BTreeMap<[i32; 3], ContainerSnapshot> {
    let mut result = BTreeMap::new();
    for origin in map.blocks.keys() {
        for y in origin[1]..origin[1] + 16 {
            for z in origin[2]..origin[2] + 16 {
                for x in origin[0]..origin[0] + 16 {
                    let position = [x, y, z];
                    if container_block(map.get(position)) {
                        result.insert(
                            position,
                            ContainerSnapshot {
                                position,
                                revision: 0,
                                items: vec![],
                            },
                        );
                    }
                }
            }
        }
    }
    result
}

impl VoxelWorld {
    pub(super) fn restore_containers(&mut self, containers: Vec<ContainerSnapshot>) -> Result<()> {
        anyhow::ensure!(
            containers.len() == self.containers.len(),
            "container/voxel count mismatch"
        );
        let mut restored = BTreeMap::new();
        for c in containers {
            anyhow::ensure!(c.revision <= i64::MAX as u64, "invalid container revision");
            anyhow::ensure!(
                container_block(self.terrain.get(c.position)),
                "container has no chest voxel"
            );
            anyhow::ensure!(
                c.items.len() <= CONTAINER_SLOTS,
                "container is over capacity"
            );
            let mut names = std::collections::HashSet::new();
            for item in &c.items {
                anyhow::ensure!(
                    !item.item_id.is_empty()
                        && item.item_id.len() <= MAX_ITEM_KEY
                        && (1..=CONTAINER_STACK_LIMIT).contains(&item.quantity)
                        && names.insert(&item.item_id),
                    "invalid container item"
                );
            }
            anyhow::ensure!(
                restored.insert(c.position, c).is_none(),
                "duplicate container coordinate"
            );
        }
        self.containers = restored;
        Ok(())
    }

    pub fn container_command(&mut self, id: u32, command: ContainerCommand) {
        let result = self.apply_container_command(id, command);
        self.report_inventory_result(id, result);
    }

    fn apply_container_command(&mut self, id: u32, command: ContainerCommand) -> Result<()> {
        let (position, transfer) = match command {
            ContainerCommand::Close => {
                let player = self.players.get_mut(&id).context("unknown player")?;
                player.actions.open_container = None;
                return Ok(());
            }
            ContainerCommand::Open { position } => (position, None),
            ContainerCommand::Transfer {
                position,
                revision,
                inventory_revision,
                slot,
                target,
                quantity,
                deposit,
            } => (
                position,
                Some(ownership::Transfer {
                    revision,
                    inventory_revision,
                    slot,
                    target,
                    quantity,
                    deposit,
                }),
            ),
        };

        self.require_external_access(id)?;
        let player = self.players.get_mut(&id).context("unknown player")?;
        anyhow::ensure!(
            player.character.hp > 0
                && self.frontier.container_reachable(
                    self.mode,
                    id,
                    &self.terrain,
                    player.character.body.position,
                    position
                ),
            "箱子太远或被遮挡。"
        );
        let chest = self.containers.get_mut(&position).context("箱子不存在。")?;
        let Some(transfer) = transfer else {
            player.actions.open_container = Some(position);
            return Ok(());
        };
        anyhow::ensure!(
            player.actions.open_container == Some(position),
            "请先打开箱子。"
        );

        /* Verify both versions and the all-or-nothing transfer together, with definition lookup kept in the world.
         * Origin Rust: anyhow::ensure!(revision == c.revision, "Container contents changed. Try again.");
         * anyhow::ensure!(
         *     inventory_revision == p.inventory.revision,
         *     "Inventory changed. Try again."
         * );
         * anyhow::ensure!(
         *     (1..=CONTAINER_STACK_LIMIT).contains(&quantity),
         *     "Invalid item or quantity."
         * );
         * let next_revision = c
         *     .revision
         *     .checked_add(1)
         *     .filter(|r| *r <= i64::MAX as u64)
         *     .context("container revision exhausted")?;
         * let next_inventory_revision = inventory::next_revision(inventory_revision)?;
         * let mut bag = p.inventory.clone();
         * let mut contents = c.items.clone();
         * let index = slot as usize;
         * if deposit {
         *     let source = bag
         *         .slots
         *         .get(index)
         *         .and_then(|s| s.as_ref())
         *         .context("Source slot is empty or invalid.")?
         *         .clone();
         *     anyhow::ensure!(source.quantity >= quantity, "Not enough items.");
         *     let existing = contents.iter().position(|s| s.stacks_with(&source));
         *     let total = existing.map_or(quantity, |i| contents[i].quantity + quantity);
         *     anyhow::ensure!(
         *         total <= CONTAINER_STACK_LIMIT
         *             && (existing.is_some() || contents.len() < CONTAINER_SLOTS),
         *         "The container is full (24 slots, one slot per tool)."
         *     );
         *     if let Some(i) = existing {
         *         contents[i].quantity = total;
         *     } else {
         *         contents.push(InventoryEntry { quantity, ..source });
         *     }
         *     if source.quantity == quantity {
         *         bag.slots[index] = None;
         *     } else {
         *         bag.slots[index].as_mut().unwrap().quantity -= quantity;
         *     }
         * } else {
         *     let source = contents.get(index).context("The item is no longer in the container.")?.clone();
         *     anyhow::ensure!(source.quantity >= quantity, "Not enough items.");
         *     let item = InventoryEntry { quantity, ..source };
         *     let limit = self.registry.stack_limit(&item.item_id);
         *     let moved = if let Some(to) = target {
         *         let destination =
         *             bag.slots.get_mut(to as usize).context("Invalid destination slot.")?;
         *         exa_simulation::inventory::insert(
         *             limit,
         *             std::slice::from_mut(destination),
         *             &item,
         *         )
         *     } else {
         *         exa_simulation::inventory::insert(limit, &mut bag.slots, &item)
         *     };
         *     anyhow::ensure!(moved == quantity, "Not enough inventory space or the destination contains a different item.");
         *     contents[index].quantity -= quantity;
         *     if contents[index].quantity == 0 {
         *         contents.remove(index);
         *     }
         * }
         * // Commit both copies only after all validation succeeds.
         * bag.revision = next_inventory_revision;
         * p.inventory = bag;
         * c.items = contents;
         * c.revision = next_revision;
         */
        let limit = if transfer.deposit {
            0 // Chest stacks have a separate fixed limit.
        } else {
            chest
                .items
                .get(usize::from(transfer.slot))
                .map_or(0, |item| self.registry.stack_limit(&item.item_id))
        };
        ownership::transfer(&mut player.character.inventory, chest, transfer, limit)
            .map_err(anyhow::Error::msg)
    }
}

#[cfg(test)]
mod tests;
