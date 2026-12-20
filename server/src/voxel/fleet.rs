//! Authority-owned vehicles. Only the world can pair a change with inventory,
//! driver position and accounting. Prepare those first, recheck access and
//! session ownership, then publish them infallibly if the fleet commit succeeds.
//! Use the latest map and local actor feet, excluding the driver / boarding
//! player. Occupancy here checks the destination, not the sweep or exit path.

use crate::items;
use exa_model::{
    item::ItemRegistry,
    vehicle::{ServiceContext, VehicleAssembly, VehicleError, VehicleSlot, CARGO_SLOTS},
};
use exa_protocol::InventoryEntry;
use exa_simulation::{
    equipment::CollisionBox,
    grid::Grid,
    vehicle::{
        drive::{DriveState, DriveStep},
        Blocked, Neighborhood, VehiclePose,
    },
};
use std::collections::{BTreeMap, HashMap};

mod snapshot;
mod spatial;
pub use snapshot::{FleetSnapshot, ParkedVehicle};
use spatial::Spatial;
#[cfg(test)]
mod tests;

pub const MAX_VEHICLES: usize = 4096;
pub const MAX_ID: u64 = i64::MAX as u64;
pub const MAX_REVISION: u64 = i64::MAX as u64;

pub type Cargo = [Option<InventoryEntry>; CARGO_SLOTS];

/// Separate namespace from actors, equipment and ground items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VehicleId(u64);

impl VehicleId {
    pub fn new(id: u64) -> Result<Self, FleetError> {
        if !(1..=MAX_ID).contains(&id) {
            return Err(FleetError::InvalidId);
        }
        Ok(Self(id))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FleetError {
    Full,
    InvalidId,
    DuplicateId,
    InvalidCounter,
    IdExhausted,
    NotFound,
    InvalidRevision,
    Stale,
    RevisionExhausted,
    InvalidDriver,
    SeatTaken,
    AlreadyDriving,
    WrongDriver,
    MissingSlot,
    InvalidItem,
    DuplicateTool,
    Registry,
    Assembly(VehicleError),
    Blocked(Blocked),
}

impl From<VehicleError> for FleetError {
    fn from(e: VehicleError) -> Self {
        Self::Assembly(e)
    }
}

#[derive(Debug, PartialEq)]
pub struct Vehicle {
    pub id: VehicleId,
    pub revision: u64,
    pub state: DriveState,
    pub assembly: VehicleAssembly,
    pub cargo: Cargo,
    /// Session-local player connection ID, never an ECS handle or saved UUID.
    pub driver: Option<u32>,
}

impl Vehicle {
    pub fn service_context(&self) -> ServiceContext {
        ServiceContext {
            occupied: self.driver.is_some(),
            moving: self.state.speed_mm_s() != 0,
            cargo_nonempty: self.cargo.iter().any(Option::is_some),
        }
    }

    pub fn occupancy(&self) -> impl Iterator<Item = CollisionBox> {
        self.state.pose.occupancy(self.driver.is_some())
    }

    fn require_parked(&self) -> Result<(), FleetError> {
        if self.driver.is_some() {
            return Err(FleetError::SeatTaken);
        }
        Ok(())
    }

    fn deposit(&self, slot: usize, mut item: InventoryEntry) -> Result<InventoryEntry, FleetError> {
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
        Ok(item)
    }
}

/// Trusted server proposals from the expected revision. Never deserialize a
/// client-supplied assembly or motion result. Cargo ownership on the other
/// side of a transfer must be validated by the world in the same transaction.
#[derive(Debug)]
pub enum Change {
    /// A1 service result from this vehicle's service_context().
    Service(VehicleAssembly),
    Deposit {
        slot: usize,
        item: InventoryEntry,
    },
    Withdraw {
        slot: usize,
        quantity: u32,
    },
    Board(u32),
    /// Complete B2b outcome, including any impact or assist debit.
    Drive {
        driver: u32,
        step: DriveStep,
    },
    /// The world first secures a safe exit or handles a lost session.
    Leave(u32),
}

#[derive(Debug, PartialEq)]
pub struct Receipt {
    pub revision: u64,
    /// Authoritative state for the driver and replication. The last usable
    /// drive revision commits the simulated pose but ends at zero speed.
    pub state: DriveState,
    pub withdrawn: Option<InventoryEntry>,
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
                let mut item = row.cargo[slot].take().expect("checked cargo");
                if let Some(tool) = item.instance {
                    tools.remove(&tool.uuid);
                }
                if quantity < item.quantity {
                    row.cargo[slot] = Some(InventoryEntry {
                        quantity: item.quantity - quantity,
                        ..item.clone()
                    });
                    item.quantity = quantity;
                }
                Some(item)
            }
        }
    }
}

pub struct Fleet {
    next_id: u64,
    records: BTreeMap<VehicleId, Vehicle>,
    spatial: Spatial,
    drivers: HashMap<u32, VehicleId>,
    tools: HashMap<[u8; 16], VehicleId>,
}

impl Default for Fleet {
    fn default() -> Self {
        Self {
            next_id: 1,
            records: BTreeMap::new(),
            spatial: Spatial::default(),
            drivers: HashMap::new(),
            tools: HashMap::new(),
        }
    }
}

impl Fleet {
    pub fn get(&self, id: VehicleId) -> Option<&Vehicle> {
        self.records.get(&id)
    }

    pub fn driven_by(&self, driver: u32) -> Option<&Vehicle> {
        self.get(*self.drivers.get(&driver)?)
    }

    pub fn tool_owner(&self, uuid: &[u8; 16]) -> Option<VehicleId> {
        self.tools.get(uuid).copied()
    }

    /// Full traversal for checkpointing, ordered by vehicle ID.
    pub fn all(&self) -> impl ExactSizeIterator<Item = &Vehicle> {
        self.records.values()
    }

    pub fn create(
        &mut self,
        pose: VehiclePose,
        map: &Grid,
        actors: &[[f32; 3]],
    ) -> Result<VehicleId, FleetError> {
        if self.records.len() >= MAX_VEHICLES {
            return Err(FleetError::Full);
        }
        let id = VehicleId::new(self.next_id).map_err(|_| FleetError::IdExhausted)?;
        self.check_space(map, actors, None, pose, false)?;
        self.spatial.insert(id, pose);
        self.records.insert(
            id,
            Vehicle {
                id,
                revision: 1,
                state: DriveState::parked(pose),
                assembly: VehicleAssembly::default(),
                cargo: Cargo::default(),
                driver: None,
            },
        );
        self.next_id += 1;
        Ok(id)
    }

    fn current(&self, id: VehicleId, expected: u64) -> Result<&Vehicle, FleetError> {
        let row = self.get(id).ok_or(FleetError::NotFound)?;
        if row.revision != expected {
            return Err(FleetError::Stale);
        }
        Ok(row)
    }

    /// Commit one logical action. A driving tick never clones cargo or
    /// rewrites unchanged column memberships. Keep a final revision for exit.
    pub fn replace(
        &mut self,
        id: VehicleId,
        expected: u64,
        change: Change,
        map: &Grid,
        actors: &[[f32; 3]],
    ) -> Result<Receipt, FleetError> {
        let commit = self.prepare_replace(id, expected, change, map, actors)?;
        Ok(commit())
    }

    /// Keep the exclusive borrow and the commit local. A rejected roster
    /// transition drops the prepared Leave without touching either index.
    pub(super) fn leave_on_death(
        &mut self,
        id: VehicleId,
        expected: u64,
        driver: u32,
        map: &Grid,
        actors: &[[f32; 3]],
        retire: impl FnOnce() -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let commit = self
            .prepare_replace(id, expected, Change::Leave(driver), map, actors)
            .map_err(|e| anyhow::anyhow!("cannot park deceased driver's vehicle: {e:?}"))?;
        retire()?;
        commit();
        Ok(())
    }

    fn prepare_replace(
        &mut self,
        id: VehicleId,
        expected: u64,
        change: Change,
        map: &Grid,
        actors: &[[f32; 3]],
    ) -> Result<impl FnOnce() -> Receipt + '_, FleetError> {
        use FleetError::*;
        let old = self.current(id, expected)?;
        let revision = expected + 1;
        let (mut state, mut assembly, mut driver) = (old.state, old.assembly, old.driver);
        let mut cargo = None;
        match change {
            Change::Board(player) => {
                if !(1..(1 << 31)).contains(&player) {
                    return Err(InvalidDriver);
                }
                if driver.is_some() {
                    return Err(SeatTaken);
                }
                if self.drivers.contains_key(&player) {
                    return Err(AlreadyDriving);
                }
                assembly.check_pedal()?;
                driver = Some(player);
            }
            Change::Leave(player) => {
                if driver != Some(player) || self.drivers.get(&player) != Some(&id) {
                    return Err(WrongDriver);
                }
                state = DriveState::parked(state.pose);
                driver = None;
            }
            Change::Drive {
                driver: player,
                step,
            } => {
                if driver != Some(player) {
                    return Err(WrongDriver);
                }
                state = step.state;
                assembly = step.assembly;
                // A collision may disable a mounted axle at rest. Driving
                // never installs or removes parts, even on an empty vehicle.
                for slot in VehicleSlot::ALL {
                    if old.assembly.durability(slot).is_some()
                        != assembly.durability(slot).is_some()
                    {
                        return Err(Assembly(VehicleError::WrongPart));
                    }
                }
                if state.speed_mm_s() != 0 || state.pose != old.state.pose {
                    assembly.check_pedal()?;
                }
                // Leave needs a stationary vehicle. No revision remains for
                // a braking tick after this one. Keep the full B2b outcome
                // (pose, assist debit and impact), changing only exit speed.
                if revision == MAX_REVISION - 1 {
                    state = DriveState::parked(state.pose);
                }
            }
            Change::Service(next) => {
                old.require_parked()?;
                if next.cargo_slots() == 0 && old.service_context().cargo_nonempty {
                    return Err(Assembly(VehicleError::CargoNotEmpty));
                }
                assembly = next;
            }
            Change::Deposit { slot, item } => {
                let item = old.deposit(slot, item)?;
                if item
                    .instance
                    .is_some_and(|tool| self.tools.contains_key(&tool.uuid))
                {
                    return Err(DuplicateTool);
                }
                cargo = Some(CargoEdit::Deposit(slot, item));
            }
            Change::Withdraw { slot, quantity } => {
                old.require_parked()?;
                let item = old
                    .cargo
                    .get(slot)
                    .and_then(Option::as_ref)
                    .ok_or(MissingSlot)?;
                if !(1..=item.quantity).contains(&quantity) {
                    return Err(InvalidItem);
                }
                cargo = Some(CargoEdit::Withdraw(slot, quantity));
            }
        }
        if revision > MAX_REVISION || (driver.is_some() && revision == MAX_REVISION) {
            return Err(RevisionExhausted);
        }
        self.check_space(map, actors, Some(id), state.pose, driver.is_some())?;

        let Self {
            records,
            spatial,
            drivers,
            tools,
            ..
        } = self;
        let row = records.get_mut(&id).ok_or(NotFound)?;
        // Nothing below this point can veto the action.
        Ok(move || {
            spatial.update(id, row.state.pose, state.pose);
            if row.driver != driver {
                if let Some(player) = row.driver {
                    drivers.remove(&player);
                }
                if let Some(player) = driver {
                    drivers.insert(player, id);
                }
            }
            let withdrawn = cargo.and_then(|edit| edit.commit(row, tools));
            row.revision = revision;
            row.state = state;
            row.assembly = assembly;
            row.driver = driver;
            Receipt {
                revision,
                state,
                withdrawn,
            }
        })
    }

    /// Pair success with the prepared frame credit. Removing even the last
    /// frame leaves the allocator watermark intact.
    pub fn recover(&mut self, id: VehicleId, expected: u64) -> Result<(), FleetError> {
        let old = self.current(id, expected)?;
        old.assembly.check_recovery(old.service_context())?;
        let pose = old.state.pose;
        self.spatial.remove(id, pose);
        self.records.remove(&id);
        Ok(())
    }

    fn check_space(
        &self,
        map: &Grid,
        actors: &[[f32; 3]],
        except: Option<VehicleId>,
        pose: VehiclePose,
        occupied: bool,
    ) -> Result<(), FleetError> {
        Neighborhood {
            map,
            actors,
            vehicles: &[],
        }
        .check(pose, occupied)
        .map_err(FleetError::Blocked)?;
        if self.conflicts(pose, occupied, except) {
            return Err(FleetError::Blocked(Blocked::Vehicle));
        }
        Ok(())
    }
}

fn check_item(item: &InventoryEntry) -> Result<(), FleetError> {
    let registry = items::registry().map_err(|_| FleetError::Registry)?;
    if !ItemRegistry::valid_saved_id(&item.item_id)
        || !(1..=registry.stack_limit(&item.item_id)).contains(&item.quantity)
    {
        return Err(FleetError::InvalidItem);
    }
    items::InstanceCheck::default()
        .check(&item.item_id, item.quantity, item.instance)
        .map_err(|_| FleetError::InvalidItem)
}
