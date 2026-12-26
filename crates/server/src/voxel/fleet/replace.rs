//! Validate a single vehicle before reserving its row for a one-shot commit.
use super::{
    check_item, Change, DriveState, DriveStep, Fleet, FleetError, Grid, InventoryEntry, Receipt,
    Spatial, Vehicle, VehicleAssembly, VehicleError, VehicleId, VehicleTarget, MAX_REVISION,
};
use exa_model::vehicle::VehicleSlot;
use std::collections::HashMap;

/// Preserve the cargo in place, even when motion changes every tick.
struct Trial {
    revision: u64,
    state: DriveState,
    assembly: VehicleAssembly,
    driver: Option<u32>,
    cargo: Option<CargoEdit>,
}

impl Fleet {
    pub(super) fn prepare_replace(
        &mut self,
        id: VehicleId,
        expected: u64,
        change: Change,
        map: &Grid,
        actors: &[[f32; 3]],
    ) -> Result<impl FnOnce() -> Receipt + '_, FleetError> {
        let old = self.current(id, expected)?;
        let trial = old.trial(change, &self.drivers, &self.tools)?;
        let occupied = trial.driver.is_some();
        let limit = if occupied {
            VehicleTarget::MAX_OCCUPIED_REVISION
        } else {
            MAX_REVISION
        };
        if trial.revision > limit {
            return Err(FleetError::RevisionExhausted);
        }
        self.check_space(map, actors, Some(id), trial.state.pose, occupied)?;

        // The collision check needs shared access to all records. Acquire the
        // exclusive row only now, before the caller can retire the driver.
        let Self {
            records,
            spatial,
            drivers,
            tools,
            ..
        } = self;
        let row = records.get_mut(&id).ok_or(FleetError::NotFound)?;
        Ok(move || trial.commit(row, spatial, drivers, tools))
    }
}

impl Trial {
    fn commit(
        self,
        row: &mut Vehicle,
        spatial: &mut Spatial,
        drivers: &mut HashMap<u32, VehicleId>,
        tools: &mut HashMap<[u8; 16], VehicleId>,
    ) -> Receipt {
        spatial.update(row.id, row.state.pose, self.state.pose);
        if row.driver != self.driver {
            if let Some(player) = row.driver {
                drivers.remove(&player);
            }
            if let Some(player) = self.driver {
                drivers.insert(player, row.id);
            }
        }
        let withdrawn = self.cargo.and_then(|edit| edit.commit(row, tools));
        row.revision = self.revision;
        row.state = self.state;
        row.assembly = self.assembly;
        row.driver = self.driver;
        Receipt {
            revision: row.revision,
            state: row.state,
            withdrawn,
        }
    }
}

impl Vehicle {
    fn trial(
        &self,
        change: Change,
        drivers: &HashMap<u32, VehicleId>,
        tools: &HashMap<[u8; 16], VehicleId>,
    ) -> Result<Trial, FleetError> {
        let next = Trial {
            revision: self.revision + 1,
            state: self.state,
            assembly: self.assembly,
            driver: self.driver,
            cargo: None,
        };
        Ok(match change {
            Change::Board(player) => {
                if !(1..(1 << 31)).contains(&player) {
                    return Err(FleetError::InvalidDriver);
                }
                self.require_parked()?;
                if drivers.contains_key(&player) {
                    return Err(FleetError::AlreadyDriving);
                }
                self.assembly.check_pedal()?;
                Trial {
                    driver: Some(player),
                    ..next
                }
            }
            Change::Leave(player) => {
                if self.driver != Some(player) || drivers.get(&player) != Some(&self.id) {
                    return Err(FleetError::WrongDriver);
                }
                Trial {
                    state: DriveState::parked(self.state.pose),
                    driver: None,
                    ..next
                }
            }
            Change::Drive { driver, step } => {
                self.check_drive(driver, &step)?;
                Trial {
                    state: step.state_for_revision(next.revision),
                    assembly: step.assembly,
                    ..next
                }
            }
            Change::Service(assembly) => {
                self.require_parked()?;
                if assembly.cargo_slots() == 0 && self.service_context().cargo_nonempty {
                    return Err(VehicleError::CargoNotEmpty.into());
                }
                Trial { assembly, ..next }
            }
            Change::Deposit { slot, item } => Trial {
                cargo: Some(self.deposit(slot, item, tools)?),
                ..next
            },
            Change::Withdraw { slot, quantity } => Trial {
                cargo: Some(self.withdraw(slot, quantity)?),
                ..next
            },
        })
    }

    fn check_drive(&self, driver: u32, step: &DriveStep) -> Result<(), FleetError> {
        if self.driver != Some(driver) {
            return Err(FleetError::WrongDriver);
        }
        // Impacts may break mounted parts but never install or remove them.
        for slot in VehicleSlot::ALL {
            if self.assembly.durability(slot).is_some() != step.assembly.durability(slot).is_some()
            {
                return Err(VehicleError::WrongPart.into());
            }
        }
        // Check the original motion before the final revision forces a stop.
        if step.state.speed_mm_s() != 0 || step.state.pose != self.state.pose {
            step.assembly.check_pedal()?;
        }
        Ok(())
    }

    fn require_parked(&self) -> Result<(), FleetError> {
        if self.driver.is_some() {
            return Err(FleetError::SeatTaken);
        }
        Ok(())
    }

    fn deposit(
        &self,
        slot: usize,
        mut item: InventoryEntry,
        tools: &HashMap<[u8; 16], VehicleId>,
    ) -> Result<CargoEdit, FleetError> {
        self.require_parked()?;
        self.assembly.check_deposit()?;
        if item.quantity == 0 {
            return Err(FleetError::InvalidItem);
        }
        if let Some(stack) = self.cargo.get(slot).ok_or(FleetError::MissingSlot)? {
            if !stack.stacks_with(&item) {
                return Err(FleetError::InvalidItem);
            }
            item.quantity = stack
                .quantity
                .checked_add(item.quantity)
                .ok_or(FleetError::InvalidItem)?;
        }
        check_item(&item)?;
        if item
            .instance
            .is_some_and(|tool| tools.contains_key(&tool.uuid))
        {
            return Err(FleetError::DuplicateTool);
        }
        Ok(CargoEdit::Deposit(slot, item))
    }

    fn withdraw(&self, slot: usize, quantity: u32) -> Result<CargoEdit, FleetError> {
        self.require_parked()?;
        let item = self
            .cargo
            .get(slot)
            .and_then(Option::as_ref)
            .ok_or(FleetError::MissingSlot)?;
        if !(1..=item.quantity).contains(&quantity) {
            return Err(FleetError::InvalidItem);
        }
        Ok(CargoEdit::Withdraw(slot, quantity))
    }
}

/// Only a split stack needs to duplicate an item key.
enum CargoEdit {
    Deposit(usize, InventoryEntry),
    Withdraw(usize, u32),
}

impl CargoEdit {
    fn commit(
        self,
        row: &mut Vehicle,
        tools: &mut HashMap<[u8; 16], VehicleId>,
    ) -> Option<InventoryEntry> {
        match self {
            Self::Deposit(slot, item) => {
                if let Some(tool) = item.instance {
                    tools.insert(tool.uuid, row.id);
                }
                row.cargo[slot] = Some(item);
                None
            }
            Self::Withdraw(slot, quantity) => {
                let stack = &mut row.cargo[slot];
                let item = stack.as_mut().expect("checked cargo");
                if quantity < item.quantity {
                    item.quantity -= quantity;
                    return Some(InventoryEntry {
                        item_id: item.item_id.clone(),
                        quantity,
                        instance: None,
                    });
                }
                if let Some(tool) = item.instance {
                    tools.remove(&tool.uuid);
                }
                stack.take()
            }
        }
    }
}
