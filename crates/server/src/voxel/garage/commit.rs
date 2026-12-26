use super::*;
use crate::{frontier_data::Energy, items::InstanceCheck};
use exa_model::vehicle::VehicleAssembly;
use exa_simulation::vehicle::VehiclePose;
use fleet::{Change, Vehicle};

mod cargo;
mod service;
mod tools;

enum Edit {
    Create(VehiclePose),
    Replace(VehicleId, u64, Update),
    Recover(VehicleId, u64),
}

enum Update {
    Service {
        assembly: VehicleAssembly,
        energy: Option<Energy>,
    },
    Deposit {
        slot: usize,
        item: InventoryEntry,
        pending: Option<InstanceCheck>,
    },
    Withdraw {
        slot: usize,
        quantity: u32,
    },
}

struct Prepared {
    edit: Edit,
    inventory: PlayerInventory,
    message: &'static str,
}

const CONFLICT: &str = "工具身份冲突，无法操作。";
const STALE: &str = "背包已变化，请重试。";
const FULL: &str = "背包空间不足。";

impl VoxelWorld {
    fn garage_vehicle(&self, target: VehicleTarget) -> Outcome<&Vehicle> {
        self.frontier
            .fleet
            .get(access::key(target.id)?)
            .filter(|v| v.revision == target.revision)
            .ok_or("车辆已变化。")
    }

    fn prepare_vehicle(&self, player: u32, intent: Intent) -> Outcome<Prepared> {
        match intent {
            Intent::Service {
                site,
                request,
                inventory_revision,
            } => self.prepare_service(player, site, request, inventory_revision),
            Intent::Cargo { target, request } => self.prepare_cargo(player, target, request),
            _ => Err("不支持此车辆操作。"),
        }
    }

    pub(super) fn commit_vehicle(
        &mut self,
        player: u32,
        intent: Intent,
        actors: &[[f32; 3]],
        edit_after: u64,
    ) -> Outcome<Success> {
        let Prepared {
            edit,
            inventory,
            message,
        } = self.prepare_vehicle(player, intent)?;
        let fleet = &mut self.frontier.fleet;
        let p = self
            .players
            .get_mut(&player)
            .expect("authenticated connection");
        let done = match edit {
            Edit::Create(pose) => {
                let id = fleet
                    .create(pose, &self.terrain, actors)
                    .map_err(|_| "车辆容量或放置空间不足。")?;
                Success::live(id, 1, message)
            }
            Edit::Replace(id, revision, update) => {
                let mut replace = |change| {
                    fleet
                        .replace(id, revision, change, &self.terrain, actors)
                        .map_err(|error| match error {
                            fleet::FleetError::Blocked(_) => "车身被阻挡或支承不足，更新失败。",
                            _ => "车辆状态或版本不允许更新。",
                        })
                };
                let receipt = match update {
                    Update::Service { assembly, energy } => {
                        let receipt = replace(Change::Service(assembly))?;
                        if let Some(energy) = energy {
                            self.frontier.energy = energy;
                        }
                        receipt
                    }
                    Update::Deposit {
                        slot,
                        item,
                        pending,
                    } => {
                        let deposit = || replace(Change::Deposit { slot, item });
                        match pending {
                            Some(tools) => self
                                .restored_instances
                                .register_pending_then(tools, deposit)?,
                            None => deposit()?,
                        }
                    }
                    // Withdrawal is already in the previewed inventory.
                    Update::Withdraw { slot, quantity } => {
                        replace(Change::Withdraw { slot, quantity })?
                    }
                };
                Success::live(id, receipt.revision, message)
            }
            Edit::Recover(id, revision) => {
                fleet.recover(id, revision).map_err(|_| "无法收回车架。")?;
                Success {
                    selected: None,
                    revision: None,
                    message,
                }
            }
        };
        p.character.inventory = inventory;
        p.actions.edit_after = edit_after;
        self.survival_dirty = true;
        Ok(done)
    }
}
