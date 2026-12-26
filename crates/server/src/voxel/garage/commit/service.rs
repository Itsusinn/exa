use super::*;
use crate::frontier_data::Transfer;
use exa_model::vehicle::VehicleError;
use exa_simulation::{
    crafting::CraftError,
    vehicle::{
        interaction::Site,
        service::{ItemChange, ServiceError, ServiceRequest, ServiceTarget, VehicleChange},
    },
};

impl VoxelWorld {
    pub(super) fn prepare_service(
        &self,
        player: u32,
        site: Site,
        request: ServiceRequest,
        inventory_revision: u64,
    ) -> Outcome<Prepared> {
        let row = match site {
            Site::Place(_) => None,
            Site::Existing(target) => Some(self.garage_vehicle(target)?),
        };
        self.check_vehicle_tools(player, row)?;
        let target = row.map_or(ServiceTarget::Placement, |v| ServiceTarget::Existing {
            assembly: v.assembly,
            context: v.service_context(),
        });
        let bag = &self.players[&player].character.inventory;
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
                let (energy, message) = preview_energy(
                    self.frontier.energy,
                    request,
                    &next.item,
                    v.assembly.fuel_millijoules(),
                    assembly.fuel_millijoules(),
                )?;
                let update = Update::Service { assembly, energy };
                (Edit::Replace(v.id, v.revision, update), message)
            }
            _ => return Err("车辆目标已变化。"),
        };
        Ok(Prepared {
            edit,
            inventory: next.inventory,
            message,
        })
    }
}

fn preview_energy(
    ledger: Energy,
    request: ServiceRequest,
    item: &ItemChange,
    before: u64,
    after: u64,
) -> Outcome<(Option<Energy>, &'static str)> {
    use ServiceRequest::*;
    let (transfer, message) = match (request, item) {
        (
            LoadFuel { source },
            ItemChange::Consumed {
                source: used,
                item_id,
            },
        ) if source == *used => (Some(Transfer::Load(item_id)), "已装入一件燃料。"),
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
    let energy = match transfer {
        Some(delta) => Some(
            ledger
                .preview(delta, before, after)
                .map_err(|_| "燃料账目不符。")?,
        ),
        None if before == after => None,
        None => return Err("燃料异常变化。"),
    };
    Ok((energy, message))
}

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
