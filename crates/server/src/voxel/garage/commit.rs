use super::*;
use crate::{
    frontier_data::{Energy, Transfer},
    items::InstanceCheck,
};
use exa_model::vehicle::VehicleError;
use exa_simulation::{
    crafting::CraftError,
    vehicle::{
        cargo::{self, CargoError, CargoView},
        interaction::Site,
        service::{ItemChange, ServiceError, ServiceTarget, VehicleChange},
        VehiclePose,
    },
};
use fleet::{Change, Vehicle};

enum Edit {
    Create(VehiclePose),
    Replace(VehicleId, u64, Change),
    Recover(VehicleId, u64),
}

pub(super) struct Prepared {
    edit: Edit,
    inventory: PlayerInventory,
    energy: Energy,
    reserve: Option<InstanceCheck>,
    message: &'static str,
}

const CONFLICT: &str = "工具身份冲突，无法操作。";
const STALE: &str = "背包已变化，请重试。";
const FULL: &str = "背包空间不足。";

fn service_error(error: ServiceError) -> &'static str {
    match error {
        ServiceError::Inventory(CraftError::RevisionMismatch) => STALE,
        ServiceError::Inventory(CraftError::NoSpace) => FULL,
        ServiceError::Inventory(_) => "背包物品或版本无效。",
        ServiceError::EmptySlot => "指定背包格为空。",
        ServiceError::EmptyFuel | ServiceError::FuelConfirmationMismatch { .. } => {
            "燃料余额不符，请重新确认。"
        }
        ServiceError::Vehicle(e) => match e {
            VehicleError::CargoNotEmpty => "请先清空货箱。",
            VehicleError::PartsInstalled => "请先拆下所有部件。",
            VehicleError::FuelRemaining => "请先用完或丢弃燃料。",
            VehicleError::NeedsRepair(_) | VehicleError::Broken(_) => "请先维修部件。",
            VehicleError::Missing(_) => "尚未安装该部件。",
            VehicleError::AlreadyInstalled(_) => "该位置已有部件。",
            VehicleError::Undamaged => "部件无需维修。",
            VehicleError::FuelCapacityExceeded => "油箱空间不足。",
            VehicleError::InvalidFuel => "燃料种类不符。",
            _ => "车辆状态、部件或材料不符。",
        },
        ServiceError::WrongTarget => "车辆目标不符。",
    }
}

fn cargo_error(error: CargoError) -> &'static str {
    match error {
        CargoError::StaleInventory => STALE,
        CargoError::MissingBox => "尚未安装货箱。",
        CargoError::BrokenBox => "货箱已损坏，只能取出。",
        CargoError::InventoryFull | CargoError::InventorySlotFull => FULL,
        CargoError::CargoSlotFull => "货格空间不足。",
        CargoError::IncompatibleTarget => "目标格物品不符。",
        CargoError::InsufficientQuantity | CargoError::EmptySource => "来源格物品不足。",
        CargoError::DuplicateUuid => CONFLICT,
        _ => "存取数量、物品或版本无效。",
    }
}

impl VoxelWorld {
    // Archive restoration checks every owner once. Subsequent moves neither
    // mint nor copy a tool. The reservation set is NOT an ownership map.
    fn check_vehicle_tools(&self, player: u32, row: Option<&Vehicle>) -> Outcome<()> {
        let roster = self.frontier.roster.as_ref().ok_or(CONFLICT)?;
        let mut seen = BTreeSet::new();
        let bag = self.players[&player]
            .character
            .inventory
            .iter()
            .map(|e| (None, e));
        let cargo = row
            .into_iter()
            .flat_map(|v| v.cargo.iter().flatten().map(move |e| (Some(v.id), e)));
        for (owner, item) in bag.chain(cargo) {
            let Some(tool) = item.instance else { continue };
            let uuid = tool.uuid;
            if !seen.insert(uuid)
                || self.frontier.fleet.tool_owner(&uuid) != owner
                || roster.taken(0, uuid)
                || self.npcs.has_uuid(&uuid)
                || self.saved_players.contains_key(&uuid)
                || self.survival.lives.contains_key(&uuid)
            {
                return Err(CONFLICT);
            }
        }
        if self.players.iter().any(|(&id, p)| {
            id != player
                && p.character
                    .inventory
                    .iter()
                    .filter_map(|e| e.instance)
                    .any(|i| seen.contains(&i.uuid))
        }) {
            return Err(CONFLICT);
        }
        Ok(())
    }

    pub(super) fn prepare_vehicle(&self, player: u32, intent: Intent) -> Outcome<Prepared> {
        let bag = &self.players[&player].character.inventory;
        let lookup = |target: VehicleTarget| {
            self.frontier
                .fleet
                .get(access::key(target.id)?)
                .filter(|v| v.revision == target.revision)
                .ok_or("车辆已变化。")
        };
        let mut energy = self.frontier.energy;
        let mut reserve = None;
        let (edit, inventory, message) = match intent {
            Intent::Service {
                site,
                request,
                inventory_revision,
            } => {
                let row = match site {
                    Site::Place(_) => None,
                    Site::Existing(t) => Some(lookup(t)?),
                };
                self.check_vehicle_tools(player, row)?;
                let target = row.map_or(ServiceTarget::Placement, |v| ServiceTarget::Existing {
                    assembly: v.assembly,
                    context: v.service_context(),
                });
                let next = request
                    .apply(self.registry, bag, inventory_revision, target)
                    .map_err(service_error)?;
                let (edit, message) = match (site, row, next.vehicle) {
                    (Site::Place(at), None, VehicleChange::Create(_)) => {
                        (Edit::Create(at.pose), "已放置车架。")
                    }
                    (_, Some(v), VehicleChange::Recover) => {
                        (Edit::Recover(v.id, v.revision), "已收回车架。")
                    }
                    (_, Some(v), VehicleChange::Replace(assembly)) => {
                        let before = v.assembly.fuel_millijoules();
                        let after = assembly.fuel_millijoules();
                        use exa_simulation::vehicle::service::ServiceRequest::*;
                        let (transfer, message) = match (request, &next.item) {
                            (
                                LoadFuel { source },
                                ItemChange::Consumed {
                                    source: used,
                                    item_id,
                                },
                            ) if source == *used => {
                                (Some(Transfer::Load(item_id)), "已装入一件燃料。")
                            }
                            (
                                DiscardFuel {
                                    expected_millijoules,
                                },
                                ItemChange::Unchanged,
                            ) => (
                                Some(Transfer::Discard(expected_millijoules)),
                                "已丢弃全部剩余燃料。",
                            ),
                            (Install { .. }, _) => (None, "已安装部件。"),
                            (Remove { .. }, _) => (None, "已拆回部件。"),
                            (Repair { .. }, _) => (None, "已维修部件。"),
                            _ => return Err("车辆变更不符。"),
                        };
                        if let Some(delta) = transfer {
                            energy = energy
                                .preview(delta, before, after)
                                .map_err(|_| "燃料账目不符。")?;
                        } else if before != after {
                            return Err("燃料异常变化。");
                        }
                        (
                            Edit::Replace(v.id, v.revision, Change::Service(assembly)),
                            message,
                        )
                    }
                    _ => return Err("车辆目标已变化。"),
                };
                (edit, next.inventory, message)
            }
            Intent::Cargo { target, request } => {
                let v = lookup(target)?;
                self.check_vehicle_tools(player, Some(v))?;
                let context = v.service_context();
                let view = CargoView {
                    revision: v.revision,
                    assembly: v.assembly,
                    occupied: context.occupied,
                    moving: context.moving,
                    slots: &v.cargo,
                };
                let next =
                    cargo::preview(self.registry, bag, view, request).map_err(cargo_error)?;
                let slot = next.cargo_slot;
                let (change, message) = match next.transfer {
                    cargo::Transfer::Deposit(item) => {
                        // New structure loot can predate its first checkpoint.
                        // Prove the exact check before changing either owner.
                        if item
                            .instance
                            .is_some_and(|i| !self.restored_instances.contains(&i.uuid))
                        {
                            let mut pending = InstanceCheck::default();
                            pending
                                .check(&item.item_id, item.quantity, item.instance)
                                .map_err(|_| CONFLICT)?;
                            reserve = Some(pending);
                        }
                        (Change::Deposit { slot, item }, "已存入货箱。")
                    }
                    cargo::Transfer::Withdraw(item) => (
                        Change::Withdraw {
                            slot,
                            quantity: item.quantity,
                        },
                        "已取入背包。",
                    ),
                };
                (
                    Edit::Replace(v.id, v.revision, change),
                    next.inventory,
                    message,
                )
            }
            _ => return Err("不支持此车辆操作。"),
        };
        Ok(Prepared {
            edit,
            inventory,
            energy,
            reserve,
            message,
        })
    }

    pub(super) fn commit_vehicle(
        &mut self,
        player: u32,
        prepared: Prepared,
        actors: &[[f32; 3]],
        edit_after: u64,
    ) -> Outcome<Success> {
        let Prepared {
            edit,
            inventory,
            energy,
            reserve,
            message,
        } = prepared;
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
            Edit::Replace(id, revision, change) => {
                let replace = || {
                    fleet
                        .replace(id, revision, change, &self.terrain, actors)
                        .map_err(|error| match error {
                            fleet::FleetError::Blocked(_) => "车身被阻挡或支承不足，更新失败。",
                            _ => "车辆状态或版本不允许更新。",
                        })
                };
                let receipt = match reserve {
                    Some(pending) => self
                        .restored_instances
                        .register_pending_then(pending, replace)?,
                    None => replace()?,
                };
                // Withdrawal is already in the previewed inventory.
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
        self.frontier.energy = energy;
        Ok(done)
    }
}
