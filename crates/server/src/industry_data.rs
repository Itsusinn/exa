//! Persistent equipment facts, committed alongside terrain, players and entities.
use crate::archive_io::{self, MappedArchive};
use anyhow::{Context, Result};
use exa_model::{Equipment, MAX_EQUIPMENT};
use exa_protocol::AIR;
use exa_simulation::{
    equipment::{rack_compatible, Footprint},
    grid::Grid,
};
use rkyv::{rancor::Error, Archive, Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

pub const DATA_VERSION: u32 = 8;
// Keep dense pipe runs to 64 cells per bucket while indexing large tanks just once per bucket.
const OCCUPANCY_EDGE: i32 = 4;
const MAGIC: &[u8; 8] = b"DNGIND08";

mod ledger;
mod records;
#[cfg(test)]
mod tests;
pub use ledger::{ExchangeLedger, UtilityLedger};

#[derive(Archive, Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum UtilityData {
    Fuel(u64),
    DrinkingWater(u32),
}

#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Component {
    pub material: String,
    pub moles: f64,
}
#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct EquipmentData {
    pub id: u64,
    pub revision: u64,
    /// Stable name; never the enum ordinal or a scene/ECS handle.
    pub kind: String,
    pub origin: [i32; 3],
    pub axis: u8,
    pub contents: Vec<Component>,
    pub internal_energy_j: f64,
    pub enabled: bool,
    pub opening: f64,
    pub pump_reversed: bool,
    pub thermal: Option<ThermalData>,
    pub pipe_ends: Option<[u8; 2]>,
    pub tank_size: Option<[u8; 2]>,
    /// Bounded MessagePack design facts; numerical results are never archived.
    pub column_design: Option<Vec<u8>>,
    pub unit_enabled: bool,
    pub utility: Option<UtilityData>,
}
#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ThermalData {
    pub mode: String,
    pub duty_fraction: f64,
    pub target_temperature_k: f64,
}

#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct IndustryArchive {
    pub data_version: u32,
    /// Internal energy is meaningful only under the property model that wrote it.
    pub thermo_revision: String,
    pub generation: String,
    pub seed: u64,
    pub last_update: u64,
    pub revision: u64,
    pub next_id: u64,
    pub equipment: Vec<EquipmentData>,
    pub ledger: ExchangeLedger,
}
impl IndustryArchive {
    pub fn capture(
        grid: &Grid,
        seed: u64,
        last_update: u64,
        generation: String,
        revision: u64,
        next_id: u64,
        ledger: ExchangeLedger,
    ) -> Result<Self> {
        anyhow::ensure!(
            grid.equipment
                .iter()
                .all(|(id, equipment)| *id == equipment.id),
            "equipment key mismatch"
        );
        let archive = Self {
            data_version: DATA_VERSION,
            thermo_revision: crate::thermo::MODEL_REVISION.into(),
            generation,
            seed,
            last_update,
            revision,
            next_id,
            equipment: grid
                .equipment
                .values()
                .map(EquipmentData::capture)
                .collect::<Result<_>>()?,
            ledger,
        };
        archive.restore(grid)?;
        Ok(archive)
    }
    pub fn restore(&self, grid: &Grid) -> Result<BTreeMap<u64, Equipment>> {
        const OCCUPIED: &str = "equipment overlaps terrain, unknown space or another device";

        anyhow::ensure!(
            self.data_version == DATA_VERSION,
            "unsupported industry archive version"
        );
        anyhow::ensure!(self.thermo_revision == crate::thermo::MODEL_REVISION,
            "unsupported thermodynamic model revision; stored inventories and energy were not changed");
        anyhow::ensure!(
            uuid::Uuid::parse_str(&self.generation)?.to_string() == self.generation,
            "invalid industry generation"
        );
        anyhow::ensure!(
            self.revision <= i64::MAX as u64
                && self.next_id > 0
                && self.next_id <= i64::MAX as u64
                && self.equipment.len() <= MAX_EQUIPMENT,
            "invalid industry counters"
        );
        let mut records = BTreeMap::new();
        // Only earlier archive records are authoritative for occupancy, even during capture.
        let mut buckets = BTreeMap::<[i32; 3], Vec<(Footprint, u64)>>::new();
        for saved in &self.equipment {
            let equipment = saved.restore()?;
            anyhow::ensure!(
                equipment.id < self.next_id && equipment.revision <= self.revision,
                "future equipment identity/revision"
            );
            let footprint = Footprint::of(&equipment);
            anyhow::ensure!(
                footprint.cells().all(|cell| grid.get(cell) == AIR),
                OCCUPIED
            );
            for key in footprint.buckets::<OCCUPANCY_EDGE>() {
                let occupants = buckets.entry(key).or_default();
                anyhow::ensure!(
                    occupants.iter().all(|(other, id)| {
                        !footprint.overlaps(*other) || rack_compatible(&records[id], &equipment)
                    }),
                    OCCUPIED
                );
                occupants.push((footprint, equipment.id));
            }
            anyhow::ensure!(
                records.insert(equipment.id, equipment).is_none(),
                "duplicate equipment identity"
            );
        }
        // Capture and load both come through here with the whole, unique device set.
        anyhow::ensure!(
            self.ledger.valid_for(records.values()),
            "invalid industry exchange ledger"
        );
        Ok(records)
    }
}

pub fn write_new(path: &Path, archive: &IndustryArchive) -> Result<()> {
    let bytes = rkyv::to_bytes::<Error>(archive).context("encode industry archive")?;
    archive_io::write_new(path, MAGIC, &bytes)
}
pub fn read(path: &Path) -> Result<IndustryArchive> {
    let mapped = MappedArchive::open(path, MAGIC)?;
    rkyv::from_bytes::<IndustryArchive, Error>(mapped.payload()).context("decode industry archive")
}
