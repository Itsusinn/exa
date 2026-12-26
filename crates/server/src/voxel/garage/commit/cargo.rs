use super::*;
use exa_simulation::vehicle::cargo::{self, CargoError, CargoRequest, CargoView, Transfer};

impl VoxelWorld {
    pub(super) fn prepare_cargo(
        &self,
        player: u32,
        target: VehicleTarget,
        request: CargoRequest,
    ) -> Outcome<Prepared> {
        let row = self.garage_vehicle(target)?;
        self.check_vehicle_tools(player, Some(row))?;
        let context = row.service_context();
        let view = CargoView {
            revision: row.revision,
            assembly: row.assembly,
            occupied: context.occupied,
            moving: context.moving,
            slots: &row.cargo,
        };
        let bag = &self.players[&player].character.inventory;
        let next = cargo::preview(self.registry, bag, view, request).map_err(cargo_error)?;
        let slot = next.cargo_slot;
        let (update, message) = match next.transfer {
            Transfer::Deposit(item) => {
                let pending = self.pending_vehicle_tool(&item)?;
                (
                    Update::Deposit {
                        slot,
                        item,
                        pending,
                    },
                    "已存入货箱。",
                )
            }
            Transfer::Withdraw(item) => (
                Update::Withdraw {
                    slot,
                    quantity: item.quantity,
                },
                "已取入背包。",
            ),
        };
        Ok(Prepared {
            edit: Edit::Replace(row.id, row.revision, update),
            inventory: next.inventory,
            message,
        })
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
