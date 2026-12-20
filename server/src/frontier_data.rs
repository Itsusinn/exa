//! Immutable frontier v1 checkpoint. No manifest publication, migration or
//! recovery defaults here. A successful read still requires world restoration.
//! Supply the generation, both clocks and counts from the same world checkpoint.
use crate::{
    archive_io::{self, MappedArchive},
    entity_data::MAX_ENTITIES,
    voxel::{
        fleet::{Fleet, FleetSnapshot, MAX_VEHICLES},
        survivors::roster::{External, Roster, Snapshot},
    },
};
use anyhow::{ensure, Context, Result};
use exa_protocol::{CharacterLife, GameMode, WorldClock};
use exa_simulation::grid::Grid;
use std::{collections::BTreeMap, path::Path};
use uuid::Uuid;

mod energy;
#[cfg(test)]
mod tests;
mod validate;
mod wire;
mod world;
pub use energy::{Energy, Transfer};
pub use world::WorldFacts;

pub const DATA_VERSION: u32 = 1;
const MAGIC: &[u8; 8] = b"DNGFRT01";
// PlayerArchive and Roster use the same bound.
const MAX_SCORES: usize = 10_000;
// 36,864 cargo slots with <=135-byte IDs, 10k patrols and 10k scores.
// The shared envelope also checks its own cap before mapping.
const MAX_PAYLOAD: usize = 12 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Counts {
    pub vehicles: u32,
    pub residents: u32,
    pub scores: u32,
}

impl Counts {
    fn checked(vehicles: usize, residents: usize, scores: usize) -> Result<Self> {
        ensure!(
            vehicles <= MAX_VEHICLES && residents <= MAX_ENTITIES && scores <= MAX_SCORES,
            "frontier count exceeds domain limit"
        );
        Ok(Self {
            vehicles: vehicles as u32,
            residents: residents as u32,
            scores: scores as u32,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Checkpoint<'a> {
    pub generation: &'a str,
    pub seed: u64,
    pub world_tick: u64,
    pub clock: WorldClock,
    pub mode: GameMode,
    pub counts: Counts,
}

impl Checkpoint<'_> {
    fn check(self) -> Result<()> {
        ensure!(self.generation.len() == 36, "invalid generation length");
        let id = Uuid::parse_str(self.generation)?;
        ensure!(
            !id.is_nil() && id.to_string() == self.generation,
            "noncanonical generation"
        );
        ensure!(
            self.clock.elapsed_ticks() <= self.world_tick && self.world_tick <= i64::MAX as u64,
            "invalid frontier clocks"
        );
        let counts = self.counts;
        Counts::checked(
            counts.vehicles as usize,
            counts.residents as usize,
            counts.scores as usize,
        )?;
        ensure!(
            self.mode == GameMode::Survival || (counts.residents == 0 && counts.scores == 0),
            "community in sandbox"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Data {
    pub fleet: FleetSnapshot,
    /// Sandbox uses empty vectors with the checkpoint seed and elapsed ticks.
    pub roster: Snapshot,
    pub energy: Energy,
}

pub struct Restored {
    pub fleet: Fleet,
    pub roster: Option<Roster>,
    pub energy: Energy,
}

impl Data {
    pub fn counts(&self) -> Result<Counts> {
        Counts::checked(
            self.fleet.vehicles.len(),
            self.roster.residents.len(),
            self.roster.scores.len(),
        )
    }

    /// Stage against the complete map including devices. The caller supplies
    /// all non-frontier UUIDs, actor reservations and duplicate-checked lives.
    /// No world or external index is mutated, including on late failure.
    pub fn restore(
        self,
        expected: Checkpoint<'_>,
        terrain: &Grid,
        lives: &BTreeMap<[u8; 16], CharacterLife>,
        tool_taken: impl Fn(&[u8; 16]) -> bool,
        external: External<'_>,
    ) -> Result<Restored> {
        self.validate(expected)?;
        let fleet = Fleet::restore(self.fleet, terrain, tool_taken)
            .map_err(|e| anyhow::anyhow!("restore frontier fleet: {e:?}"))?;
        ensure!(
            !fleet.all().any(|v| v.occupancy().any(external.occupied)),
            "vehicle overlaps actor"
        );
        let roster = match expected.mode {
            GameMode::Sandbox => {
                ensure!(lives.is_empty(), "survival lives in sandbox");
                None
            }
            GameMode::Survival => Some(
                Roster::restore(
                    expected.seed,
                    expected.clock,
                    lives,
                    &self.roster,
                    terrain,
                    External {
                        occupied: &|area| {
                            (external.occupied)(area)
                                || fleet.obstacles(area, None).any(|b| b.overlaps(&area))
                        },
                        ..external
                    },
                )
                .map_err(|e| anyhow::anyhow!("restore frontier residents: {e:?}"))?,
            ),
        };
        Ok(Restored {
            fleet,
            roster,
            energy: self.energy,
        })
    }
}

/// Write once, after validating all local facts. The world must validate
/// external references and publish the manifest only after all writes succeed.
pub fn write_new(path: &Path, expected: Checkpoint<'_>, data: &Data) -> Result<()> {
    data.validate(expected)?;
    let bytes = wire::encode(expected, data)?;
    ensure!(bytes.len() <= MAX_PAYLOAD, "frontier payload too large");
    archive_io::write_new(path, MAGIC, &bytes)
}

/// Fully owned local facts. No fallback for a missing or invalid v1 file.
pub fn read(path: &Path, expected: Checkpoint<'_>) -> Result<Data> {
    expected.check()?;
    let len = path.metadata().context("stat frontier")?.len();
    ensure!(
        len <= (MAX_PAYLOAD + exa_codec::archive::HEADER) as u64,
        "frontier file too large"
    );
    let file = MappedArchive::open(path, MAGIC)?;
    let bytes = file.payload();
    ensure!(bytes.len() <= MAX_PAYLOAD, "frontier payload too large");
    let data = wire::decode(bytes, expected)?;
    data.validate(expected)?;
    Ok(data)
}
