//! Check the complete route against one authority snapshot before taking write access.
use super::*;
use exa_simulation::{equipment::routed_pipe, pipe_route};
use industry::{Construction, IndustryState};

pub(super) enum Plan {
    Start(PipeAnchor),
    Cancel,
    Lay {
        devices: Vec<Equipment>,
        edit_after: u64,
    },
}

impl VoxelWorld {
    pub(super) fn plan_pipe(
        &self,
        player: u32,
        p: &Player,
        command: &EquipmentCommand,
    ) -> Result<Plan> {
        if matches!(command, EquipmentCommand::CancelPipe { .. }) {
            return Ok(Plan::Cancel);
        }
        self.require_external_access(player)?;
        anyhow::ensure!(
            p.character.hp > 0 && p.actions.open_container.is_none(),
            "当前无法铺管。"
        );
        let bag = &p.character.inventory;
        let slot = usize::from(bag.selected);
        anyhow::ensure!(
            slot < HOTBAR_SLOTS
                && bag
                    .slots
                    .get(slot)
                    .and_then(Option::as_ref)
                    .is_some_and(|item| item.item_id == PIPE_ITEM && item.quantity > 0),
            "请先选择快捷栏中的管道。"
        );
        let feet = p.character.body.position;
        match *command {
            EquipmentCommand::BeginPipe { yaw, pitch, .. } => {
                // The shared ray already selected an open port on this immutable grid.
                self.aimed_pipe_anchor(player, feet, yaw, pitch)
                    .map(Plan::Start)
            }
            EquipmentCommand::LayPipe {
                start,
                end,
                ref cells,
                yaw,
                pitch,
                inventory_revision,
                ..
            } => {
                anyhow::ensure!(
                    p.connection.pipe_start() == Some(start),
                    "铺管起点与服务端记录不符。"
                );
                let start_port = self.open_pipe_port(start)?;
                self.open_pipe_port(end)?;
                anyhow::ensure!(
                    distance(feet, start_port.position) <= PIPE_START_RANGE,
                    "离铺管起点过远。"
                );
                let aimed = self.aimed_pipe_anchor(player, feet, yaw, pitch)?;
                anyhow::ensure!(aimed == end, "终点已变化、被遮挡或超距。");
                anyhow::ensure!(self.tick >= p.actions.edit_after, "操作过快，请稍后重试。");
                anyhow::ensure!(inventory_revision == bag.revision, "物品栏已变化，请重试。");
                self.plan_pipe_batch(start, end, cells)
            }
            _ => unreachable!("only pipe construction requests reach planning"),
        }
    }

    fn plan_pipe_batch(
        &self,
        start: PipeAnchor,
        end: PipeAnchor,
        cells: &[[i32; 3]],
    ) -> Result<Plan> {
        let ends =
            pipe_route::validate(&self.terrain, start, end, cells).map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            !cells.is_empty()
                && cells.len() <= MAX_PIPE_ROUTE
                && self.terrain.equipment.len() + cells.len() <= MAX_EQUIPMENT,
            "管路长度或设备数量超出上限。"
        );
        let revision = inventory::next_revision(self.industry.revision())?;
        let mut next_id = self.industry.next_equipment_id();
        let mut devices = Vec::with_capacity(cells.len());
        for (&origin, pipe_ends) in cells.iter().zip(ends) {
            let equipment = routed_pipe(origin, pipe_ends, next_id, revision);
            anyhow::ensure!(equipment.valid(), "管段位置或接头无效。");
            self.check_construction_space(&equipment, Construction::LayPipe)?;
            next_id = next_id
                .checked_add(1)
                .filter(|id| *id <= i64::MAX as u64)
                .context("设备标识已耗尽。")?;
            devices.push(equipment);
        }
        Ok(Plan::Lay {
            devices,
            edit_after: self.next_edit_tick()?,
        })
    }
}

impl Plan {
    pub(super) fn commit(
        self,
        industry: &mut IndustryState,
        terrain: &mut Grid,
        p: &mut Player,
        tick: u64,
    ) -> Result<(PipeRouteStage, Option<PipeAnchor>)> {
        let (devices, edit_after) = match self {
            Self::Start(anchor) => return Ok((PipeRouteStage::Started, Some(anchor))),
            Self::Cancel => return Ok((PipeRouteStage::Cancelled, None)),
            Self::Lay {
                devices,
                edit_after,
            } => (devices, edit_after),
        };
        /* Publish the prevalidated batch through a single verified map and inventory transition.
         * Origin Rust: let mut bag = p.inventory.clone();
         *                 let mut needed = cells.len() as u32;
         *                 for slot in &mut bag.slots {
         *                     if let Some(item) = slot {
         *                         if item.item_id == PIPE_ITEM {
         *                             let taken = needed.min(item.quantity);
         *                             item.quantity -= taken;
         *                             needed -= taken;
         *                             if item.quantity == 0 {
         *                                 *slot = None;
         *                             }
         *                         }
         *                     }
         *                 }
         *                 anyhow::ensure!(needed == 0, "Not enough pipes in inventory. No segments placed.");
         *                 bag.revision = inventory::next_revision(bag.revision)?;
         *                 // No fallible operation follows: inventory, IDs and every pipe commit together.
         *                 for device in devices {
         *                     self.terrain.equipment.insert(device.id, device);
         *                 }
         *                 self.industry.commit_revision(revision)?;
         *                 *self.industry.next_equipment_id_for_test_mut() = next_id;
         *                 let p = self.players.get_mut(&player).unwrap();
         *                 p.inventory = bag;
         *                 p.edit_after = self.tick + 6;
         */
        industry
            .commit_pipe(&mut terrain.equipment, &mut p.character.inventory, devices)
            .map_err(anyhow::Error::msg)?;
        p.actions.edit_after = edit_after;
        p.construction(tick);
        Ok((PipeRouteStage::Laid, None))
    }
}
