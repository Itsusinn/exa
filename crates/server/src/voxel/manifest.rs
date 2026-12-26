//! Decode and validate the world manifest before restoring its checkpoint.
use super::{regions, survival, terrain, FrontierReference, Save, VoxelWorld};
use anyhow::{ensure, Context, Result};
use exa_protocol::{GameMode, WorldClock, WORLD_HEIGHT};
use exa_simulation::grid::Grid;
use std::{io::Cursor, path::Path};

#[cfg(test)]
mod tests;

fn decode(bytes: &[u8]) -> Result<Save> {
    let payload = bytes.strip_prefix(b"DNG3D001").context(
        "not a 3D save; 2D saves are preserved and cannot be loaded here. Use a new EXA_SAVE_PATH",
    )?;
    let mut cursor = Cursor::new(payload);
    let saved = rmp_serde::from_read(&mut cursor).context("decode 3D world")?;
    ensure!(
        cursor.position() as usize == payload.len(),
        "trailing world manifest data"
    );
    Ok(saved)
}

struct Manifest {
    seed: u64,
    generation: String,
    mode: GameMode,
    clock: WorldClock,
    towns: terrain::towns::Archive,
    frontier: FrontierReference,
    survival: Option<survival::SurvivalArchive>,
    generated_columns: Option<Vec<[i32; 2]>>,
}

impl Manifest {
    fn validate(saved: Save) -> Result<Self> {
        ensure!(
            saved.size == [0, WORLD_HEIGHT, 0],
            "unsupported 3D save dimensions"
        );
        ensure!(
            saved.entity_archive.is_some() && saved.industry_archive.is_some(),
            "missing entity or industry checkpoint"
        );
        let mode = saved.mode.context("missing world mode")?;
        let clock = saved.clock.context("missing world calendar")?;
        ensure!(
            saved.survival.is_some() == (mode == GameMode::Survival),
            "missing or unexpected survival state"
        );
        let towns = saved.towns.context("missing or unexpected town archive")?;
        let frontier = saved.frontier.context("missing frontier reference")?;
        ensure!(
            saved.blocks.is_empty() && saved.containers.is_empty() && saved.items.is_none(),
            "flat data in chunk-based world"
        );
        let generation = saved.chunk_archive.context("missing chunk checkpoint")?;
        ensure!(
            saved.player_archive.as_ref() == Some(&generation)
                && saved.entity_archive.as_ref() == Some(&generation)
                && saved.industry_archive.as_ref() == Some(&generation),
            "checkpoint generation mismatch"
        );
        let id = uuid::Uuid::parse_str(&generation)?;
        ensure!(
            id.to_string() == generation && !id.is_nil(),
            "invalid checkpoint reference"
        );
        ensure!(
            frontier.generation == generation,
            "frontier checkpoint mismatch"
        );
        Ok(Self {
            seed: saved.seed,
            generation,
            mode,
            clock,
            towns,
            frontier,
            survival: saved.survival,
            generated_columns: saved.generated_columns,
        })
    }
}

// Check even the presence of the list only after the region archives have loaded.
fn validate_columns(columns: Option<Vec<[i32; 2]>>, terrain: &Grid) -> Result<()> {
    let columns = columns.context("missing generated column manifest")?;
    let mut remaining = terrain.columns();
    ensure!(
        columns.len() == remaining.len()
            && columns.into_iter().all(|column| remaining.remove(&column)),
        "missing or unexpected generated columns"
    );
    Ok(())
}

impl VoxelWorld {
    pub fn load(path: &Path) -> Result<Self> {
        Self::validate_generation()?;
        let bytes = std::fs::read(path).context("read 3D world")?;
        let saved = Manifest::validate(decode(&bytes)?)?;
        let (decoded, tick, checkpoints) =
            regions::load(path, &saved.generation, saved.seed, &bytes)?;
        validate_columns(saved.generated_columns, &decoded.terrain)?;

        let mut world = Self::with_towns(saved.seed, decoded.terrain, Some(saved.towns))?;
        world.restore_containers(decoded.containers)?;
        world.load_player_checkpoint(path, saved.generation, decoded.items)?;
        ensure!(
            saved.clock.elapsed_ticks() <= tick,
            "world calendar exceeds simulation tick"
        );
        world.clock = saved.clock;
        world.mode = saved.mode;
        world.tick = tick;
        world.checkpoints = checkpoints;
        world.load_entity_checkpoint(path, &saved.frontier.generation)?;
        world.load_industry_checkpoint(path, &saved.frontier.generation)?;
        world.restore_survival(saved.survival)?;
        world.restore_item_ids()?;
        world.load_frontier_checkpoint(path, saved.frontier)?;
        Ok(world)
    }
}
