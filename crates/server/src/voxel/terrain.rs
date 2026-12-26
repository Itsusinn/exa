use super::VoxelWorld;
use anyhow::ensure;
use exa_protocol::*;
use exa_simulation::grid::Grid;
#[cfg(test)]
use exa_simulation::palette::CELLS;

mod column;
pub(super) use column::preview;

#[path = "ecology.rs"]
mod ecology;
#[path = "roads.rs"]
mod roads;
#[path = "structures.rs"]
mod structures;
#[path = "towns.rs"]
pub(super) mod towns;

/// Highest dry, walkable surface with sky above and room for a player.
pub(super) fn standing_position(map: &Grid, x: i32, z: i32) -> Option<[f32; 3]> {
    for y in (0..WORLD_HEIGHT).rev() {
        let block = map.get([x, y, z]);
        if block == AIR {
            continue;
        }
        if matches!(
            block,
            255 | WATER
                | ICE
                | WOOD
                | LEAVES
                | BIRCH_WOOD
                | BIRCH_LEAVES
                | PINE_WOOD
                | PINE_LEAVES
                | CHEST
        ) || block_parts(block).is_some()
            || y + 3 >= WORLD_HEIGHT
        {
            return None;
        }
        let position = [x as f32 + 0.5, (y + 1) as f32, z as f32 + 0.5];
        return (!exa_simulation::overlaps_grid(position, map)).then_some(position);
    }
    None
}

pub(super) fn spawn_sites(map: &Grid) -> Vec<[f32; 3]> {
    // Search only the bounded initial region; exploration must not move /spawn.
    let mut cells = Vec::new();
    for [cx, cz] in map.columns() {
        if !(-4..8).contains(&cx) || !(-4..8).contains(&cz) {
            continue;
        }
        for z in cz * CHUNK_EDGE..cz * CHUNK_EDGE + CHUNK_EDGE {
            for x in cx * CHUNK_EDGE..cx * CHUNK_EDGE + CHUNK_EDGE {
                cells.push([x, z]);
            }
        }
    }
    cells.sort_by_key(|p| {
        let [x, z] = p.map(|v| v.div_euclid(CHUNK_EDGE));
        (
            (-x).max(x - 3).max(-z).max(z - 3).max(0),
            (p[0] - 28).pow(2) + (p[1] - 32).pow(2),
            p[1],
            p[0],
        )
    });
    cells
        .into_iter()
        .filter_map(|[x, z]| standing_position(map, x, z))
        .collect()
}

/// World generation could not place the initial population on safe terrain.
#[derive(Debug)]
pub struct InsufficientSpawnLand;

impl std::fmt::Display for InsufficientSpawnLand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Not enough safe land in the spawn area. Try a different world seed.")
    }
}

impl std::error::Error for InsufficientSpawnLand {}

pub(super) fn generate(world: &mut VoxelWorld) -> anyhow::Result<()> {
    // Usually the first 4x4 columns suffice. Expand only if the origin is water
    // or lacks safe ground. Never create an artificial island/platform fallback.
    for radius in 0..=4 {
        for z in -radius..4 + radius {
            for x in -radius..4 + radius {
                world.ensure_column([x, z])?;
            }
        }
        // No provisional origin during expansion. All bootstrap columns
        // belong exclusively to the existing natural spawn procedure.
        let sites = spawn_sites(&world.terrain);
        if sites.len() >= 64 {
            world.spawn_sites = sites;
            return Ok(());
        }
    }
    Err(InsufficientSpawnLand.into())
}

pub(super) fn validate_structures() -> anyhow::Result<()> {
    structures::catalog().map(|_| ())
}

/// Geometry-only fixture helper, never used to explore an authoritative world.
#[cfg(test)]
pub(super) fn ensure_column(map: &mut Grid, seed: u64, c: [i32; 2]) -> anyhow::Result<()> {
    if map.has_column(c) || !valid_column(c) {
        return Ok(());
    }
    let blocks = build_column(seed, c)?;
    for (y, section) in blocks.as_chunks::<CELLS>().0.iter().enumerate() {
        map.apply_chunk(
            [c[0] * CHUNK_EDGE, y as i32 * CHUNK_EDGE, c[1] * CHUNK_EDGE],
            section,
        );
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn build_column(seed: u64, c: [i32; 2]) -> anyhow::Result<Vec<u8>> {
    thread_local! {static PREVIEW:std::cell::RefCell<Option<(u64,std::sync::Arc<towns::Towns>)>>=const{std::cell::RefCell::new(None)};}
    PREVIEW.with_borrow_mut(|cache| {
        if cache.as_ref().is_none_or(|(s, _)| *s != seed) {
            *cache = Some((seed, towns::Towns::new(seed, Default::default())?));
        }
        preview(seed, c, &cache.as_ref().unwrap().1)
    })
}

fn generate_column(
    seed: u64,
    c: [i32; 2],
    layout: Option<&super::town_layout::TownLayout>,
    mut containers: Option<&mut Vec<ContainerSnapshot>>,
) -> anyhow::Result<Vec<u8>> {
    ensure!(valid_column(c), "invalid terrain column");
    let mut blocks = ecology::column(seed, c);
    structures::apply_column(seed, c, &mut blocks, containers.as_deref_mut())?;
    if let Some(layout) = layout {
        structures::paint_town(seed, c, layout, &mut blocks, containers)?;
    }
    Ok(blocks)
}
