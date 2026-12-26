//! One recipient's public rows from one authoritative frame.
//!
//! The sender takes whole vehicles intersecting near columns, plus the cars
//! of all players shown as driving (including distant players). An anchor
//! alone cannot decide visibility. Geometry, completeness, seat alignment,
//! frame order and private views belong to the enclosing world update.

use crate::{
    column_at, community::Resident, vehicle::VehicleSnapshot, Actor3d, NearColumns,
    MAX_LOADED_COLUMNS,
};
use exa_model::{community::Faction, population::ResidentId};
use std::collections::BTreeMap;

pub mod frame;
pub mod ground;
pub mod notices;
pub mod private;
#[cfg(test)]
mod tests;
mod wire;
pub mod world;

pub use exa_model::vehicle::MAX_VEHICLES;
/// At most one resident per faction per home column.
pub const MAX_RESIDENTS: usize = MAX_LOADED_COLUMNS * Faction::ALL.len();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    TooManyVehicles,
    TooManyResidents,
    VehicleOrder,
    ResidentOrder,
    InvalidVehicle,
    InvalidResident,
    DuplicateDriver,
    InvalidReceiver,
    DistantResident,
    ResidentAsActor,
    InvalidDriverActor,
    DuplicateDriverActor,
    MissingDriverActor,
}

/// Strictly increasing IDs in each collection. Decoding and encoding check
/// the collections. Call validate_for with the *same* frame before use.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PublicScene {
    vehicles: Vec<VehicleSnapshot>,
    residents: Vec<Resident>,
}

impl PublicScene {
    pub fn new(vehicles: Vec<VehicleSnapshot>, residents: Vec<Resident>) -> Result<Self, Error> {
        let scene = Self {
            vehicles,
            residents,
        };
        scene.validate()?;
        Ok(scene)
    }

    pub fn vehicles(&self) -> &[VehicleSnapshot] {
        &self.vehicles
    }

    pub fn residents(&self) -> &[Resident] {
        &self.residents
    }

    pub fn vehicle(&self, id: u64) -> Option<&VehicleSnapshot> {
        let index = self
            .vehicles
            .binary_search_by_key(&id, |v| v.target.id)
            .ok()?;
        self.vehicles.get(index)
    }

    pub fn resident(&self, id: u32) -> Option<&Resident> {
        let index = self.residents.binary_search_by_key(&id, |r| r.id).ok()?;
        self.residents.get(index)
    }

    pub fn validate(&self) -> Result<(), Error> {
        self.checked_drivers().map(|_| ())
    }

    // Retain only occupied IDs. The bool tracks whether an actor matched.
    fn checked_drivers(&self) -> Result<BTreeMap<u32, bool>, Error> {
        if self.vehicles.len() > MAX_VEHICLES {
            return Err(Error::TooManyVehicles);
        }
        if self.residents.len() > MAX_RESIDENTS {
            return Err(Error::TooManyResidents);
        }
        if !self.vehicles.is_sorted_by(|a, b| a.target.id < b.target.id) {
            return Err(Error::VehicleOrder);
        }
        if !self.residents.is_sorted_by(|a, b| a.id < b.id) {
            return Err(Error::ResidentOrder);
        }
        let mut drivers = BTreeMap::new();
        for vehicle in &self.vehicles {
            vehicle.validated_assembly().ok_or(Error::InvalidVehicle)?;
            if let Some(driver) = vehicle.driver {
                if drivers.insert(driver.player_id, false).is_some() {
                    return Err(Error::DuplicateDriver);
                }
            }
        }
        for resident in &self.residents {
            resident.validate().map_err(|_| Error::InvalidResident)?;
        }
        Ok(drivers)
    }

    /// Use the authoritative body position even when the recipient has no
    /// actor during a life transition. Only seated IDs require live players.
    /// One scan of actors, with no index or allocation for zombies.
    /// A missing resident says nothing about ownership or access outside
    /// this frame. The authority checks global ID conflicts separately.
    pub fn validate_for(&self, position: [f32; 3], actors: &[Actor3d]) -> Result<(), Error> {
        self.validate_view(position, actors).map(|_| ())
    }

    /// Return the same extent used to validate residents so the receiver can
    /// check complete vehicle footprints against it.
    pub fn validate_view(
        &self,
        position: [f32; 3],
        actors: &[Actor3d],
    ) -> Result<NearColumns, Error> {
        let view = NearColumns::at(position).ok_or(Error::InvalidReceiver)?;
        let mut drivers = self.checked_drivers()?;
        for resident in &self.residents {
            // Resident::validate already binds the feet to the encoded home.
            if !view.contains(column_at(resident.position)) {
                return Err(Error::DistantResident);
            }
        }
        for actor in actors {
            // Entity v2 can restore a zombie anywhere in the high half.
            // Only these two prefixes can collide with a resident row.
            if ResidentId::from_raw(actor.id).is_some()
                && (actor.kind != 1 || self.resident(actor.id).is_some())
            {
                return Err(Error::ResidentAsActor);
            }
            if actor.id > i32::MAX as u32 {
                continue;
            }
            if let Some(seen) = drivers.get_mut(&actor.id) {
                if actor.kind != 0 || actor.hp <= 0 {
                    return Err(Error::InvalidDriverActor);
                }
                if *seen {
                    return Err(Error::DuplicateDriverActor);
                }
                *seen = true;
            }
        }
        if drivers.values().any(|seen| !seen) {
            return Err(Error::MissingDriverActor);
        }
        Ok(view)
    }
}
