//! Authoritative equipment transactions and atomic publication of background fluid results.
use super::*;
mod construction;
mod control;
mod exchange;
mod flow;
pub(super) mod power;
mod state;
mod subscription;
use exa_simulation::{equipment::WorldHit, inventory::insert};
pub(super) use exchange::Exchange;
pub(super) use state::IndustryState;
pub(super) use subscription::EquipmentSubscription;

pub(super) enum Construction {
    Place,
    LayPipe,
}

impl VoxelWorld {
    pub(super) fn equipment_target(
        &self,
        viewer: u32,
        p: &Player,
        yaw: f32,
        pitch: f32,
    ) -> Option<WorldHit> {
        let feet = p.character.body.position;
        self.frontier
            .with_interaction(self.mode, viewer, feet, |view| {
                view.target(&self.terrain, feet, yaw, pitch)
            })?
    }

    pub(super) fn industry_kit(&mut self, id: u32) -> Result<()> {
        let p = self.players.get_mut(&id).context("玩家尚未连接。")?;
        let mut bag = p.character.inventory.clone();
        for stack in &self.gameplay.industry_kit {
            anyhow::ensure!(
                insert(
                    self.registry.stack_limit(&stack.item),
                    &mut bag.slots,
                    &InventoryEntry {
                        instance: None,
                        item_id: stack.item.clone(),
                        quantity: stack.quantity
                    }
                ) == stack.quantity,
                "物品栏空间不足，未领取任何工业补给。"
            );
        }
        bag.revision = inventory::next_revision(bag.revision)?;
        p.character.inventory = bag;
        Ok(())
    }

    pub fn equipment_command(&mut self, player: u32, command: EquipmentCommand) {
        if let EquipmentCommand::Utility(request) = command {
            self.utility_command(player, request);
            return;
        }
        if self.mode == GameMode::Survival
            && !self.is_seated_survivor(player)
            && matches!(
                command,
                EquipmentCommand::Place { .. }
                    | EquipmentCommand::Remove { .. }
                    | EquipmentCommand::BeginPipe { .. }
                    | EquipmentCommand::LayPipe { .. }
            )
        {
            if let Some(p) = self.players.get_mut(&player) {
                p.actions.interrupt_rest();
            }
        }
        if let EquipmentCommand::CheckAssembly {
            request_id,
            id,
            revision,
            yaw,
            pitch,
        } = command
        {
            self.check_assembly(player, request_id, id, revision, yaw, pitch);
            return;
        }
        if matches!(
            command,
            EquipmentCommand::BeginPipe { .. }
                | EquipmentCommand::LayPipe { .. }
                | EquipmentCommand::CancelPipe { .. }
        ) {
            self.pipe_command(player, command);
            return;
        }
        let result = self.apply_equipment_command(player, command);
        if let Some(p) = self.players.get_mut(&player) {
            p.actions.container_error = result.err().map_or_else(String::new, |e| e.to_string());
        }
    }

    fn apply_equipment_command(&mut self, player: u32, command: EquipmentCommand) -> Result<()> {
        match command {
            EquipmentCommand::Place { .. } | EquipmentCommand::Remove { .. } => {
                self.apply_construction(player, command)
            }
            EquipmentCommand::Configure { .. } | EquipmentCommand::ConfigureThermal { .. } => {
                self.apply_control(player, &command)
            }
            EquipmentCommand::SetUnitEnabled { .. } => self.apply_unit_request(player, command),
            EquipmentCommand::BeginPipe { .. }
            | EquipmentCommand::LayPipe { .. }
            | EquipmentCommand::CancelPipe { .. }
            | EquipmentCommand::CheckAssembly { .. }
            | EquipmentCommand::Utility(_) => unreachable!("handled by equipment_command"),
        }
    }

    fn equipment_edit_after(&self) -> Result<u64> {
        self.tick.checked_add(6).context("操作时间已耗尽。")
    }

    pub fn industry_ledger(&self) -> &crate::industry_data::ExchangeLedger {
        self.industry.ledger_ref()
    }

    pub(super) fn equipment_occupies(&self, cell: [i32; 3]) -> bool {
        self.terrain.equipment.at_cell(cell).next().is_some()
    }

    pub(super) fn broadcast_equipment(&mut self) {
        self.broadcast_assembly_reports();
        self.expire_pipe_starts();
        let revision = self.industry.revision();
        let mut slow = Vec::new();
        for (&id, p) in &mut self.players {
            if let Err(error) = p.view.equipment.publish(
                &p.view.sent_columns,
                revision,
                &self.terrain.equipment,
                |message| p.connection.queue_required(message),
            ) {
                slow.push((id, error));
            }
        }
        for (id, error) in slow {
            self.delivery_failed(id, error);
        }
    }

    pub(super) fn load_industry_checkpoint(&mut self, path: &Path, generation: &str) -> Result<()> {
        let archive_path = regions::archive_path(path, regions::INDUSTRY, generation);
        use crate::industry_data;
        let archive = industry_data::read(&archive_path)?;
        anyhow::ensure!(
            archive.generation == generation
                && archive.seed == self.world_seed
                && archive.last_update == self.tick,
            "industry checkpoint identity mismatch"
        );
        let equipment = archive.restore(&self.terrain)?;
        self.terrain.equipment.replace(equipment);
        self.industry
            .restore_archive(archive.revision, archive.next_id, archive.ledger);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
