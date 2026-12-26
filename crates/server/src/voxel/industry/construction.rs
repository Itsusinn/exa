//! Authoritative placement, removal and the shared construction space checks.
use super::*;
use exa_simulation::{
    actor_bounds,
    equipment::{collision_boxes, Footprint, Placement},
};

impl VoxelWorld {
    pub(super) fn apply_construction(
        &mut self,
        player: u32,
        command: EquipmentCommand,
    ) -> Result<()> {
        self.require_external_access(player)?;
        let p = self.players.get(&player).context("玩家尚未连接。")?;
        anyhow::ensure!(
            p.character.hp > 0 && p.actions.open_container.is_none(),
            "当前无法操作设备。"
        );
        anyhow::ensure!(self.tick >= p.actions.edit_after, "操作过快，请稍后重试。");
        let revision = inventory::next_revision(self.industry.revision())?;
        let bag = &p.character.inventory;
        let edit_after = self.equipment_edit_after()?;
        let builder = match command {
            EquipmentCommand::Place {
                target: expected,
                yaw,
                pitch,
                kind,
                axis,
                tank_size,
                column_design,
                inventory_revision,
                slot,
            } => {
                anyhow::ensure!(inventory_revision == bag.revision, "物品栏已变化，请重试。");
                anyhow::ensure!(
                    self.terrain.equipment.len() < MAX_EQUIPMENT,
                    "世界设备数量已达到 {MAX_EQUIPMENT} 台上限。"
                );
                anyhow::ensure!(
                    slot < HOTBAR_SLOTS as u8 && slot == bag.selected,
                    "请选择当前快捷栏设备。"
                );
                let item = bag
                    .slots
                    .get(slot as usize)
                    .and_then(Option::as_ref)
                    .context("当前快捷栏为空。")?;
                anyhow::ensure!(
                    item.item_id == kind.item_id() && item.quantity > 0,
                    "当前物品与设备不符。"
                );
                let hit = self.placement_hit(player, p, yaw, pitch, expected)?;
                let device = Placement {
                    kind,
                    axis,
                    tank_size,
                    column_design,
                }
                .at(hit, self.industry.next_equipment_id(), revision);
                anyhow::ensure!(device.valid(), "设备方向或位置无效。");
                self.industry.placement_successor()?;
                self.check_construction_space(&device, Construction::Place)?;
                let bag_revision = inventory::next_revision(bag.revision)?;

                // Only the selected stack changes. Hold its slot across publication.
                let builder = self.players.get_mut(&player).unwrap();
                let bag = &mut builder.character.inventory;
                let slot = &mut bag.slots[slot as usize];
                let item = slot.as_mut().unwrap();
                self.industry
                    .commit_placement(&mut self.terrain.equipment, device)?;
                item.quantity -= 1;
                if item.quantity == 0 {
                    *slot = None;
                }
                bag.revision = bag_revision;
                builder
            }
            EquipmentCommand::Remove {
                id,
                revision: expected_revision,
                yaw,
                pitch,
                inventory_revision,
            } => {
                anyhow::ensure!(inventory_revision == bag.revision, "物品栏已变化，请重试。");
                let hit = self
                    .equipment_target(player, p, yaw, pitch)
                    .context("设备太远或被遮挡。")?;
                anyhow::ensure!(hit.equipment == Some(id), "设备目标已变化或被遮挡。");
                let equipment = self.terrain.equipment.get(&id).context("设备已被拆除。")?;
                anyhow::ensure!(
                    equipment.revision == expected_revision,
                    "设备已变化，请重试。"
                );
                let refunded = self.refund_slots(bag, equipment)?;
                let bag_revision = inventory::next_revision(bag.revision)?;

                let builder = self.players.get_mut(&player).unwrap();
                self.industry
                    .commit_removal(&mut self.terrain.equipment, id, revision)?;
                builder.character.inventory.slots = refunded;
                builder.character.inventory.revision = bag_revision;
                builder
            }
            _ => unreachable!("only construction requests reach apply_construction"),
        };
        builder.actions.edit_after = edit_after;
        builder.construction(self.tick);
        Ok(())
    }

    fn placement_hit(
        &self,
        player: u32,
        p: &Player,
        yaw: f32,
        pitch: f32,
        expected: [i32; 3],
    ) -> Result<WorldHit> {
        let feet = p.character.body.position;
        let hit = self
            .frontier
            .with_interaction(self.mode, player, feet, |view| {
                view.target(&self.terrain, feet, yaw, pitch)
                    .ok_or_else(|| self.construction_miss(feet, yaw, pitch, "目标太远或被遮挡。"))
            })
            .context("目标太远或被遮挡。")??;
        anyhow::ensure!(
            hit.position == expected && hit.normal != [0; 3],
            "目标已变化，请重新瞄准。"
        );
        Ok(hit)
    }

    fn refund_slots(
        &self,
        bag: &PlayerInventory,
        equipment: &Equipment,
    ) -> Result<Vec<Option<InventoryEntry>>> {
        anyhow::ensure!(equipment.is_empty(), "设备中仍有物料，不能拆除。");
        anyhow::ensure!(
            equipment.kind != EquipmentKind::PipeRack
                || !self
                    .terrain
                    .equipment
                    .at_cell(equipment.origin)
                    .any(|above| above.kind == EquipmentKind::Pipe),
            "请先拆除管架承托的管道。"
        );
        let mut slots = bag.slots.clone();
        anyhow::ensure!(
            insert(
                self.registry.stack_limit(equipment.kind.item_id()),
                &mut slots,
                &InventoryEntry {
                    instance: None,
                    item_id: equipment.kind.item_id().into(),
                    quantity: 1
                }
            ) == 1,
            "物品栏已满，无法收取设备。"
        );
        Ok(slots)
    }

    // Only after the live crosshair missed. The static comparison can
    // explain a lost hit but never returns a surface or selects a port.
    pub(in crate::voxel) fn construction_miss(
        &self,
        feet: [f32; 3],
        yaw: f32,
        pitch: f32,
        fallback: &'static str,
    ) -> anyhow::Error {
        if exa_simulation::equipment::target(&self.terrain, feet, yaw, pitch).is_some() {
            anyhow::anyhow!("视线被车辆、驾驶员或居民挡住。")
        } else {
            anyhow::Error::msg(fallback)
        }
    }

    pub(in crate::voxel) fn check_construction_space(
        &self,
        device: &Equipment,
        action: Construction,
    ) -> Result<()> {
        let footprint = match action {
            Construction::Place => Footprint::of(device),
            Construction::LayPipe => Footprint::cell(device.origin),
        };
        anyhow::ensure!(
            footprint.cells().all(|cell| self.terrain.get(cell) == AIR)
                && !self.terrain.equipment.conflicts(device),
            match action {
                Construction::Place => "设备占用范围与地形、其他设备或未加载区块冲突。",
                Construction::LayPipe => "管路与设备、地形或未知区域冲突。",
            }
        );
        anyhow::ensure!(
            !self
                .ground
                .items()
                .iter()
                .any(|item| footprint.contains(item.position.map(|v| v.floor() as i32))),
            match action {
                Construction::Place => "请先拾取设备占用位置的物品。",
                Construction::LayPipe => "请先拾取管路位置的物品。",
            }
        );
        let boxes = collision_boxes(device);
        let collides = |feet| {
            let actor = actor_bounds(feet);
            boxes.iter().any(|shape| shape.overlaps(&actor))
        };
        anyhow::ensure!(
            !self
                .players
                .values()
                .any(|p| p.character.hp > 0 && collides(p.character.body.position))
                && !self.npcs.equipment_blocked(device, collides),
            match action {
                Construction::Place => "不能在角色身体内建造设备。",
                Construction::LayPipe => "不能在角色身体内铺管。",
            }
        );
        self.check_frontier_device(device, &boxes)
    }
}
