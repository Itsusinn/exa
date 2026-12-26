use super::*;
use exa_simulation::{equipment::Footprint, inventory::insert, targeting::target_block};

impl VoxelWorld {
    pub fn edit_block(&mut self, id: u32, command: BlockEdit) {
        let result = self.apply_block_edit(id, command);
        self.report_inventory_result(id, result);
    }

    fn apply_block_edit(&mut self, id: u32, c: BlockEdit) -> Result<()> {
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
        let feet = p.character.body.position;
        let visible = self
            .frontier
            .with_interaction(self.mode, id, feet, |view| {
                view.target_block(&self.terrain, feet, c.yaw, c.pitch)
            })
            .context("目标太远或被遮挡。")?;
        let Some(hit) = visible else {
            // A support or occupied cell may itself be hidden by the body
            // it protects. Preserve that more specific construction veto.
            // A static hit here is diagnostic only and can never authorize.
            if let Some(hit) = target_block(&self.terrain, feet, c.yaw, c.pitch)
                .filter(|h| h.position == c.target && self.terrain.get(h.position) == c.expected)
            {
                if !c.place {
                    self.check_frontier_edit(hit.position, AIR)?;
                } else if c.slot == p.character.inventory.selected
                    && c.slot < HOTBAR_SLOTS as u8
                    && hit.normal != [0; 3]
                {
                    if let Some(block) = p.character.inventory.slots[c.slot as usize]
                        .as_ref()
                        .filter(|item| item.quantity > 0)
                        .and_then(|item| self.registry.item_block(&item.item_id))
                    {
                        let cell = std::array::from_fn(|i| hit.position[i] + hit.normal[i]);
                        if self.terrain.get(cell) == AIR {
                            self.check_frontier_edit(cell, placed_block(block, c.yaw))?;
                        }
                    }
                }
            }
            anyhow::bail!("目标太远或被遮挡。");
        };
        anyhow::ensure!(
            hit.position == c.target && self.terrain.get(hit.position) == c.expected,
            "目标方块已变化，请重新瞄准。"
        );
        let mut bag = p.character.inventory.clone();
        bag.revision = inventory::next_revision(bag.revision)?;
        let (position, block) = if c.place {
            anyhow::ensure!(
                c.slot < HOTBAR_SLOTS as u8 && c.slot == bag.selected,
                "请选择当前快捷栏方块。"
            );
            let item = bag.slots[c.slot as usize]
                .as_mut()
                .context("当前快捷栏为空。")?;
            let block = self
                .registry
                .item_block(&item.item_id)
                .context("当前物品不是可放置方块。")?;
            anyhow::ensure!(item.quantity > 0 && hit.normal != [0; 3], "无法放置方块。");
            let position = std::array::from_fn(|i| hit.position[i] + hit.normal[i]);
            anyhow::ensure!(
                exa_protocol::valid_voxel(position)
                    && position[1] > 0
                    && self.terrain.get(position) == AIR
                    && !self.equipment_occupies(position),
                "放置位置被占用或超出世界边界。"
            );
            let block = placed_block(block, c.yaw);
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
            item.quantity -= 1;
            if item.quantity == 0 {
                bag.slots[c.slot as usize] = None;
            }
            (position, block)
        } else {
            anyhow::ensure!(hit.position[1] > 0, "世界底层不可破坏。");
            let item_id = self
                .registry
                .block_item_id(c.expected)
                .context("该方块不可破坏。")?;
            if container_block(c.expected) {
                let chest = self
                    .containers
                    .get(&hit.position)
                    .context("箱子状态不可用。")?;
                anyhow::ensure!(chest.items.is_empty(), "请先取空容器再破坏。");
            }
            anyhow::ensure!(
                insert(
                    self.registry.stack_limit(item_id),
                    &mut bag.slots,
                    &InventoryEntry {
                        instance: None,
                        item_id: item_id.into(),
                        quantity: 1
                    }
                ) == 1,
                "物品栏已满，无法收取方块。"
            );
            (hit.position, AIR)
        };
        let new_revision = if container_block(block) {
            anyhow::ensure!(!self.containers.contains_key(&position), "箱子位置冲突。");
            let retired = self.retired_chests.get(&position).copied().unwrap_or(0);
            anyhow::ensure!(retired < i64::MAX as u64, "箱子版本已耗尽。");
            retired + 1
        } else {
            0
        };
        self.check_frontier_edit(position, block)?;
        let edit_after = self.next_edit_tick()?;
        // Commit terrain, container and inventory together after all checks pass.
        self.terrain.set(position, block);
        self.distant
            .invalidate([position[0].div_euclid(16), position[2].div_euclid(16)]);
        if container_block(c.expected) && !c.place {
            let previous = self.containers.remove(&position).expect("checked chest");
            self.retired_chests.insert(position, previous.revision);
            for player in self.players.values_mut() {
                if player.actions.open_container == Some(position) {
                    player.actions.open_container = None;
                    player.actions.container_error = "箱子已被破坏。".into();
                }
            }
        }
        if container_block(block) {
            self.retired_chests.remove(&position);
            self.containers.insert(
                position,
                ContainerSnapshot {
                    position,
                    revision: new_revision,
                    items: vec![],
                },
            );
        }
        let p = self.players.get_mut(&id).unwrap();
        p.character.inventory = bag;
        if !c.place && self.mode == GameMode::Survival {
            p.character.recovery.mine();
        }
        p.actions.edit_after = edit_after;
        self.dirty_chunks.insert(Grid::origin(position));
        p.construction(self.tick);
        Ok(())
    }

    pub(super) fn broadcast_terrain(&mut self) {
        let dirty = std::mem::take(&mut self.dirty_chunks);
        let messages: Vec<_> = dirty
            .into_iter()
            .map(|origin| ServerMessage::Chunk3d {
                origin,
                blocks: self.terrain.chunk(origin),
            })
            .collect();
        let mut slow = vec![];
        for (&id, p) in &self.players {
            if let Err(error) = messages
                .iter()
                .filter(|m| match m {
                    ServerMessage::Chunk3d { origin, .. } => p
                        .view
                        .sent_columns
                        .contains(&[origin[0] / 16, origin[2] / 16]),
                    _ => false,
                })
                .try_for_each(|m| p.connection.queue_required(m.clone()))
            {
                slow.push((id, error));
            }
        }
        for (id, error) in slow {
            self.delivery_failed(id, error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn world() -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
        world_in(GameMode::Sandbox)
    }
    fn world_in(mode: GameMode) -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
        let mut map = Grid::empty();
        for z in 0..64 {
            for x in 0..64 {
                map.set([x, 0, z], STONE);
            }
        }
        let mut w = VoxelWorld::with_map(1, map).unwrap();
        w.mode = mode;
        w.npcs.clear();
        w.ground.items_for_test_mut().clear();
        let (tx, mut rx) = mpsc::channel(128);
        w.register_profile(1, [1; 16], "Builder".into(), tx)
            .unwrap();
        while rx.try_recv().is_ok() {}
        w.players.get_mut(&1).unwrap().character.body.position = [10.5, 1.0, 10.5];
        w.terrain.set([10, 2, 7], STONE);
        w.terrain.set([10, 2, 6], STONE);
        w.stream_chunks();
        while rx.try_recv().is_ok() {}
        (w, rx)
    }
    fn command(w: &VoxelWorld, place: bool) -> BlockEdit {
        let p = &w.players[&1];
        let hit = target_block(&w.terrain, p.character.body.position, 0.0, 0.0).unwrap();
        BlockEdit {
            target: hit.position,
            expected: w.terrain.get(hit.position),
            yaw: 0.0,
            pitch: 0.0,
            place,
            slot: p.character.inventory.selected,
            inventory_revision: p.character.inventory.revision,
        }
    }
    #[test]
    fn exhausted_edit_deadline_preserves_terrain_and_inventory_until_a_valid_retry() {
        let (mut w, _rx) = world();
        let before = w.players[&1].character.inventory.clone();
        let dirty = w.dirty_chunks.clone();
        let edit = command(&w, false);
        let target = edit.target;
        let block = edit.expected;
        w.tick = u64::MAX - 5;
        w.edit_block(1, edit);
        let p = &w.players[&1];
        assert_eq!(p.actions.container_error, "操作时间已耗尽。");
        assert_eq!(p.actions.edit_after, 0);
        assert_eq!(p.pending_sounds(), 0);
        assert_eq!(p.character.inventory, before);
        assert_eq!(w.terrain.get(target), block);
        assert_eq!(w.dirty_chunks, dirty);

        w.tick = u64::MAX - 6;
        w.edit_block(1, command(&w, false));
        let p = &w.players[&1];
        assert!(p.actions.container_error.is_empty());
        assert_eq!(p.actions.edit_after, u64::MAX);
        assert_eq!(p.pending_sounds(), 1);
        assert_eq!(p.character.inventory.revision, before.revision + 1);
        assert_eq!(w.terrain.get(target), AIR);
        assert!(w.dirty_chunks.contains(&Grid::origin(target)));
    }

    #[test]
    fn npc_across_boundary_blocks_placement_without_debit() {
        let (mut w, _rx) = world();
        w.apply_block_edit(1, command(&w, false)).unwrap();
        w.tick += 6;
        let original = w.players[&1].character.inventory.clone();
        w.spawn_test_npc(1, [10.5, 1., 8.1]);
        assert!(
            w.apply_block_edit(1, command(&w, true))
                .unwrap_err()
                .to_string()
                .contains("角色身体"),
            "Missing actor obstruction warning"
        );
        assert_eq!(w.players[&1].character.inventory, original);
        assert_eq!(w.terrain.get([10, 2, 7]), AIR);
    }

    #[test]
    fn rest_interrupts_on_edit_but_only_mining_success_costs_fatigue() {
        let (mut w, _rx) = world_in(GameMode::Survival);
        // Survival registration initializes the roster and fills slots 0–2.
        // Select the first free slot so we can place the mined block back.
        w.players.get_mut(&1).unwrap().character.inventory.selected = 3;
        w.players.get_mut(&1).unwrap().start_rest(1).unwrap();
        let mine = command(&w, false);
        w.edit_block(1, mine.clone());
        assert!(w.players[&1].actions.container_error.is_empty());
        assert_eq!(w.terrain.get([10, 2, 7]), AIR);
        assert!(w.players[&1].actions.rest().is_none());
        assert_eq!(w.players[&1].character.recovery.fatigue(), 3);
        w.players.get_mut(&1).unwrap().start_rest(2).unwrap();
        w.edit_block(1, mine);
        assert!(
            w.players[&1].actions.container_error == "操作过快，请稍后重试。",
            "Wrong edit cooldown error"
        );
        assert!(w.players[&1].actions.rest().is_none());
        assert_eq!(w.players[&1].character.recovery.fatigue(), 3);
        w.tick += 6;
        w.players.get_mut(&1).unwrap().start_rest(3).unwrap();
        w.edit_block(1, command(&w, true));
        assert!(w.players[&1].actions.container_error.is_empty());
        assert!(w.players[&1].actions.rest().is_none());
        assert_eq!(w.players[&1].character.recovery.fatigue(), 3);
        assert_eq!(w.terrain.get([10, 2, 7]), STONE);
    }

    #[test]
    fn negative_coordinate_edits_use_euclidean_chunk_ownership() {
        let (mut w, mut rx) = world();
        super::super::terrain::ensure_column(&mut w.terrain, 1, [-1, 0]).unwrap();
        // Explicit empty test chamber; natural terrain can now occupy this height.
        for z in 5..=11 {
            for x in -12..=-9 {
                for y in 20..=23 {
                    w.terrain.set([x, y, z], AIR);
                }
            }
        }
        w.players.get_mut(&1).unwrap().character.body.position = [-10.5, 20.0, 10.5];
        w.terrain.set([-11, 21, 7], STONE);
        w.terrain.set([-11, 21, 6], STONE);
        for _ in 0..13 {
            w.stream_chunks();
            while rx.try_recv().is_ok() {}
        }
        w.apply_block_edit(1, command(&w, false)).unwrap();
        w.broadcast_terrain();
        match rx.try_recv().unwrap() {
            ServerMessage::Chunk3d { origin, blocks } => {
                assert_eq!(origin, [-16, 16, 0]);
                let mut map = Grid::unknown();
                map.apply_chunk(origin, &blocks);
                assert_eq!(map.get([-11, 21, 7]), AIR);
            }
            _ => panic!("expected negative section edit"),
        }
        w.tick += 6;
        w.apply_block_edit(1, command(&w, true)).unwrap();
        assert_eq!(w.terrain.get([-11, 21, 7]), STONE);
        assert!(w.players[&1].character.inventory.is_empty());
    }
    #[test]
    fn place_and_collect_furniture_and_road_steps_at_cardinal_yaws() {
        let (mut w, _rx) = world();
        let cell = [24, 1, 24];
        let center = [24.5, 1., 24.5];
        for base in FurnitureKind::ALL
            .map(|k| k.block(FurnitureFacing::PosZ))
            .into_iter()
            .chain([ROAD_STEP, ROAD_LANDING])
        {
            for (turn, facing) in FurnitureFacing::ALL.into_iter().enumerate() {
                let yaw = turn as f32 * std::f32::consts::FRAC_PI_2;
                let normal = facing.front_normal();
                let p = w.players.get_mut(&1).unwrap();
                p.character.body.position =
                    std::array::from_fn(|i| center[i] + normal[i] as f32 * 2.);
                let block = rotate_block(base, turn as u8);
                let item = InventoryEntry {
                    instance: None,
                    quantity: 1,
                    item_id: w.registry.block_item_id(block).unwrap().into(),
                };
                p.character.inventory.slots[0] = Some(item.clone());
                let place = BlockEdit {
                    target: [24, 0, 24],
                    expected: STONE,
                    yaw,
                    pitch: (-exa_simulation::EYE_HEIGHT).atan2(2.),
                    place: true,
                    slot: 0,
                    inventory_revision: p.character.inventory.revision,
                };
                w.tick += 6;
                w.apply_block_edit(1, place.clone()).unwrap();
                assert_eq!(w.terrain.get(cell), block);
                assert!(w.players[&1].character.inventory.is_empty());
                assert_eq!(w.containers.contains_key(&cell), container_block(block));
                w.tick += 6;
                assert!(w.apply_block_edit(1, place.clone()).is_err());
                let part = block_parts(block).unwrap()[0];
                let h = (part.min[1] + part.max[1]) * 0.5;
                let depth = if normal[0] == 0 { 2 } else { 0 };
                let d =
                    2. + normal[depth] as f32 * (0.5 - (part.min[depth] + part.max[depth]) * 0.5);
                // Shelves have open centres. Aim at the middle plank.
                let pitch = if furniture(block).is_some_and(|(k, _)| k == FurnitureKind::Shelf) {
                    (0.68 - exa_simulation::EYE_HEIGHT).atan2(2.)
                } else {
                    (h - exa_simulation::EYE_HEIGHT).atan2(d)
                };
                let mine = BlockEdit {
                    target: cell,
                    expected: block,
                    pitch,
                    place: false,
                    inventory_revision: w.players[&1].character.inventory.revision,
                    ..place
                };
                w.apply_block_edit(1, mine)
                    .unwrap_or_else(|e| panic!("{block} {facing:?}: {e}"));
                assert_eq!(w.terrain.get(cell), AIR);
                assert!(!w.containers.contains_key(&cell));
                assert_eq!(w.players[&1].character.inventory.slots[0], Some(item));
            }
        }
    }

    #[test]
    fn every_new_block_can_be_collected_placed_and_saved_above_old_ceiling() {
        let (mut w, _rx) = world();
        w.players.get_mut(&1).unwrap().character.body.position = [10.5, 65.0, 10.5];
        w.terrain.set([10, 66, 6], STONE);
        for block in SAND..=COPPER_ORE {
            w.terrain.set([10, 66, 7], block);
            w.tick += 6;
            w.apply_block_edit(1, command(&w, false)).unwrap();
            assert_eq!(w.terrain.get([10, 66, 7]), AIR);
            assert_eq!(
                w.players[&1].character.inventory.slots[0]
                    .as_ref()
                    .unwrap()
                    .item_id,
                w.registry.block_item_id(block).unwrap()
            );
            w.tick += 6;
            w.apply_block_edit(1, command(&w, true)).unwrap();
            assert_eq!(w.terrain.get([10, 66, 7]), block);
            assert!(w.players[&1].character.inventory.is_empty());
            w.terrain.set([block as i32, 100, 12], block);
        }
        let dir = crate::test_dir("ecology-edit");
        let path = dir.path().join("world3d.bin");
        w.save(&path).unwrap();
        assert_eq!(VoxelWorld::load(&path).unwrap().terrain, w.terrain);
    }
    #[test]
    fn committed_edits_attract_a_hidden_listener_once_per_transaction() {
        let (mut w, mut rx) = world();
        for y in 1..=3 {
            w.terrain.set([13, y, 10], STONE);
        }
        let h = w.spawn_test_npc(1, [17.5, 1., 10.5]);
        for place in [false, true] {
            let c = command(&w, place);
            w.edit_block(1, c.clone());
            assert!(w.players[&1].actions.container_error.is_empty());
            w.edit_block(1, c);
            assert!(!w.players[&1].actions.container_error.is_empty());
            assert_eq!(w.players[&1].pending_sounds(), 1);
            let x = w.npcs.npc(h).body.position[0];
            for _ in 0..6 {
                w.tick();
                while rx.try_recv().is_ok() {}
            }
            assert_eq!(w.players[&1].pending_sounds(), 0);
            assert!(w.npcs.npc(h).body.position[0] < x - 0.2);
        }
    }

    #[test]
    fn break_place_conserve_inventory_broadcast_and_persist() {
        let (mut w, mut rx) = world();
        let c = command(&w, false);
        w.apply_block_edit(1, c.clone()).unwrap();
        assert_eq!(w.terrain.get([10, 2, 7]), AIR);
        assert_eq!(
            w.players[&1].character.inventory.slots[0],
            Some(InventoryEntry {
                instance: None,
                item_id: "exa:stone".into(),
                quantity: 1
            })
        );
        assert!(w.apply_block_edit(1, c.clone()).is_err());
        w.broadcast_terrain();
        match rx.try_recv().unwrap() {
            ServerMessage::Chunk3d { origin, blocks } => {
                assert_eq!(origin, [0, 0, 0]);
                let mut map = Grid::unknown();
                assert!(map.apply_chunk(origin, &blocks));
                assert_eq!(map.get([10, 2, 7]), AIR);
            }
            other => panic!("expected terrain update: {other:?}"),
        }
        w.tick += 6;
        assert!(w.apply_block_edit(1, c).is_err()); // Stale inventory/target cannot duplicate drops.
        w.apply_block_edit(1, command(&w, true)).unwrap();
        assert_eq!(w.terrain.get([10, 2, 7]), STONE);
        assert!(w.players[&1].character.inventory.is_empty());
        w.tick += 6;
        w.apply_block_edit(1, command(&w, false)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("world3d.bin");
        w.save(&path).unwrap();
        let mut restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain.get([10, 2, 7]), AIR);
        let (tx, _rx) = mpsc::channel(64);
        restored
            .register_profile(2, [1; 16], "Renamed".into(), tx)
            .unwrap();
        assert_eq!(
            restored.players[&2].character.inventory.slots[0]
                .as_ref()
                .unwrap()
                .quantity,
            1
        );
    }
    #[test]
    fn denied_edits_preserve_world_and_items() {
        let (mut w, _rx) = world();
        let valid = command(&w, false);
        for c in [
            BlockEdit {
                yaw: f32::NAN,
                ..valid.clone()
            },
            BlockEdit {
                target: [10, 2, 6],
                ..valid.clone()
            },
            BlockEdit {
                inventory_revision: 3,
                ..valid.clone()
            },
            BlockEdit {
                expected: WOOD,
                ..valid.clone()
            },
        ] {
            assert!(w.apply_block_edit(1, c).is_err());
        }
        w.players.get_mut(&1).unwrap().character.body.position[2] = 15.0;
        assert!(w.apply_block_edit(1, valid.clone()).is_err());
        w.players.get_mut(&1).unwrap().character.body.position[2] = 10.5;
        w.players
            .get_mut(&1)
            .unwrap()
            .character
            .inventory
            .slots
            .fill(Some(InventoryEntry {
                instance: None,
                item_id: "exa:stone".into(),
                quantity: 64,
            }));
        let before = w.players[&1].character.inventory.clone();
        assert!(w.apply_block_edit(1, valid).is_err());
        assert_eq!(w.terrain.get([10, 2, 7]), STONE);
        assert_eq!(w.players[&1].character.inventory, before);
        // Placement in the builder or another actor must not consume items.
        w.terrain.set([10, 2, 9], STONE);
        assert!(w.apply_block_edit(1, command(&w, true)).is_err());
        w.terrain.set([10, 2, 9], AIR);
        let (tx, _other) = mpsc::channel(64);
        w.register_player(2, tx).unwrap();
        w.players.get_mut(&2).unwrap().character.body.position = [10.5, 1.0, 8.5];
        assert!(w.apply_block_edit(1, command(&w, true)).is_err());
        assert_eq!(w.terrain.get([10, 2, 8]), AIR);
        assert_eq!(w.players[&1].character.inventory, before);
    }
    #[test]
    fn chests_must_be_empty_and_replacement_has_fresh_container() {
        verify_storage_replacement(CHEST);
    }
    #[test]
    fn cabinet_must_be_empty_and_replacement_rejects_retired_actions() {
        verify_storage_replacement(FurnitureKind::Cabinet.block(FurnitureFacing::PosZ));
    }
    fn verify_storage_replacement(block: u8) {
        let (mut w, _rx) = world();
        let pos = [10, 2, 7];
        w.terrain.set(pos, block);
        w.containers.insert(
            pos,
            ContainerSnapshot {
                position: pos,
                revision: 4,
                items: vec![InventoryEntry {
                    instance: None,
                    item_id: "exa:supplies".into(),
                    quantity: 2,
                }],
            },
        );
        assert!(w.apply_block_edit(1, command(&w, false)).is_err());
        assert_eq!(w.containers[&pos].items[0].quantity, 2);
        w.containers.get_mut(&pos).unwrap().items.clear();
        let (tx, _other) = mpsc::channel(64);
        w.register_player(2, tx).unwrap();
        w.players.get_mut(&2).unwrap().actions.open_container = Some(pos);
        w.apply_block_edit(1, command(&w, false)).unwrap();
        assert!(!w.containers.contains_key(&pos));
        assert!(w.players[&2].actions.open_container.is_none());
        w.tick += 6;
        w.apply_block_edit(1, command(&w, true)).unwrap();
        assert_eq!(w.terrain.get(pos), block);
        w.ensure_column([0, 0]).unwrap();
        assert!(w.npcs.is_empty());
        assert_eq!(w.containers[&pos].revision, 5);
        // A delayed deposit may arrive after the observer reopens the new chest.
        let observer = w.players.get_mut(&2).unwrap();
        observer.character.body.position = [11.5, 1., 9.5];
        observer.character.inventory.slots[0] = Some(InventoryEntry {
            item_id: "exa:stone".into(),
            quantity: 1,
            instance: None,
        });
        let before = observer.character.inventory.clone();
        w.container_command(2, ContainerCommand::Open { position: pos });
        assert_eq!(w.players[&2].actions.open_container, Some(pos));
        w.container_command(
            2,
            ContainerCommand::Transfer {
                position: pos,
                revision: 4,
                inventory_revision: before.revision,
                slot: 0,
                target: None,
                quantity: 1,
                deposit: true,
            },
        );
        assert!(
            w.players[&2].actions.container_error.contains("变化"),
            "Missing storage replacement warning"
        );
        assert_eq!(w.players[&2].character.inventory, before);
        assert!(w.containers[&pos].items.is_empty());
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        let dir = tempfile::tempdir_in(root).unwrap();
        let path = dir.path().join("world3d.bin");
        w.save(&path).unwrap();
        let loaded = VoxelWorld::load(&path).unwrap();
        assert_eq!(loaded.terrain.get(pos), block);
        assert_eq!(loaded.containers[&pos], w.containers[&pos]);
    }
    #[test]
    fn floor_and_unknown_space_are_protected_and_slow_peers_do_not_block() {
        let (mut w, _rx) = world();
        let feet = [10.5, 1.0, 10.5];
        w.terrain.set([10, 0, 10], STONE);
        let c = BlockEdit {
            target: [10, 0, 10],
            expected: STONE,
            yaw: 0.0,
            pitch: -1.5,
            place: false,
            slot: 0,
            inventory_revision: 0,
        };
        assert_eq!(w.players[&1].character.body.position, feet);
        assert!(w.apply_block_edit(1, c).is_err());
        assert_eq!(w.terrain.get([10, 0, 10]), STONE);
        let (tx, _full) = mpsc::channel(32);
        for seq in 0..32 {
            tx.try_send(ServerMessage::Pong { seq }).unwrap();
        }
        w.register_player(2, tx).unwrap();
        w.players
            .get_mut(&2)
            .unwrap()
            .view
            .sent_columns
            .insert([0, 0]);
        w.apply_block_edit(1, command(&w, false)).unwrap();
        w.broadcast_terrain();
        assert!(w.players.contains_key(&1));
        assert!(!w.players.contains_key(&2));
    }
}
