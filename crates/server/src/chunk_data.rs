//! Chunk columns and paletted 16³ sections inspired by Minecraft Chunk_format.
//! This is a versioned rkyv format, not NBT or an Anvil region file.
use crate::{
    archive_io::{self, MappedArchive},
    player_data::ItemStack,
};
use anyhow::{Context, Result};
use exa_codec::section as codec;
use exa_protocol::{
    ContainerSnapshot, GroundItem3d, InventoryEntry, CHUNK_EDGE, CONTAINER_SLOTS,
    CONTAINER_STACK_LIMIT,
};
use exa_simulation::grid::{Grid, PalettedSection};
use rkyv::{rancor::Error, Archive, Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

pub const DATA_VERSION: u32 = 3;
const MAGIC: &[u8; 8] = b"DNGCHK01";
#[cfg(test)]
const BLOCKS: usize = exa_model::palette::CELLS;
const IDS: [&str; exa_protocol::BLOCK_IDS.len()] = exa_protocol::BLOCK_IDS;

#[cfg(test)]
mod capture_tests;
#[cfg(test)]
mod codec_tests;

#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct BlockStates {
    pub palette: Vec<String>,
    pub data: Vec<u64>,
}
#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Section {
    pub y: i32,
    pub block_states: BlockStates,
}
#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct BlockEntity {
    pub id: String,
    pub position: [i32; 3],
    pub revision: u64,
    pub items: Vec<ItemStack>,
}
#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ItemEntity {
    pub id: u32,
    pub position: [f32; 3],
    pub item: String,
}
#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Chunk {
    pub data_version: u32,
    pub x_pos: i32,
    pub z_pos: i32,
    pub y_pos: i32,
    pub status: String,
    pub last_update: u64,
    pub sections: Vec<Section>,
    pub block_entities: Vec<BlockEntity>,
    pub entities: Vec<ItemEntity>,
}
#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ChunkArchive {
    pub data_version: u32,
    pub size: [i32; 3],
    pub seed: u64,
    pub generation: String,
    pub last_update: u64,
    pub chunks: Vec<Chunk>,
}

pub struct RestoredChunks {
    pub terrain: Grid,
    pub containers: Vec<ContainerSnapshot>,
    pub items: Vec<GroundItem3d>,
}

impl BlockStates {
    fn capture(section: &PalettedSection) -> Result<Self> {
        let (palette_ids, data) =
            codec::capture(section.view(), IDS.len()).context("invalid runtime section")?;
        Ok(Self {
            palette: palette_ids
                .iter()
                .map(|&b| IDS[b as usize].into())
                .collect(),
            data,
        })
    }
    fn restore(&self) -> Result<(Vec<u8>, usize)> {
        anyhow::ensure!(
            !self.palette.is_empty() && self.palette.len() <= IDS.len(),
            "invalid block palette"
        );
        let mut used = [false; IDS.len()];
        let mut palette = [0; IDS.len()];
        for (i, name) in self.palette.iter().enumerate() {
            let id = IDS
                .iter()
                .position(|known| *known == name)
                .context("unknown block state")?;
            anyhow::ensure!(!used[id], "duplicate block state");
            used[id] = true;
            palette[i] = id as u8;
        }
        let palette = &palette[..self.palette.len()];
        let blocks = codec::restore(&self.data, palette)?;
        // Most sections have no storage blocks. Only count actual cells when
        // the palette allows one, since a valid archive can have unused IDs.
        let containers = if palette.iter().copied().any(exa_protocol::container_block) {
            blocks
                .iter()
                .filter(|&&b| exa_protocol::container_block(b))
                .count()
        } else {
            0
        };
        Ok((blocks, containers))
    }
}

fn capture_terrain(terrain: &Grid, tick: u64) -> Result<Vec<Chunk>> {
    let columns = terrain.columns();
    anyhow::ensure!(
        columns.iter().all(|c| terrain.has_column(*c)),
        "invalid world grid length"
    );
    let mut chunks = Vec::with_capacity(columns.len());
    for [x, z] in columns {
        let mut sections = Vec::with_capacity(exa_protocol::SECTIONS_PER_COLUMN);
        for y in 0..exa_protocol::WORLD_HEIGHT / CHUNK_EDGE {
            let origin = [x * CHUNK_EDGE, y * CHUNK_EDGE, z * CHUNK_EDGE];
            sections.push(Section {
                y,
                block_states: BlockStates::capture(&terrain.blocks[&origin])?,
            });
        }
        chunks.push(Chunk {
            data_version: DATA_VERSION,
            x_pos: x,
            z_pos: z,
            y_pos: 0,
            status: "game:full".into(),
            last_update: tick,
            sections,
            block_entities: Vec::new(),
            entities: Vec::new(),
        });
    }
    Ok(chunks)
}

// Search in Grid::columns order ([x, z]) before sorting for disk ([z, x]).
fn chunk_for_entity(chunks: &mut [Chunk], column: [i32; 2]) -> Result<&mut Chunk> {
    let index = chunks
        .binary_search_by_key(&column, |c| [c.x_pos, c.z_pos])
        .ok()
        .context("entities outside saved world")?;
    Ok(&mut chunks[index])
}

impl ChunkArchive {
    pub fn capture(
        terrain: &Grid,
        containers: &BTreeMap<[i32; 3], ContainerSnapshot>,
        items: &[GroundItem3d],
        seed: u64,
        generation: String,
        tick: u64,
    ) -> Result<Self> {
        let mut chunks = capture_terrain(terrain, tick)?;
        for chest in containers.values() {
            let [x, _, z] = chest.position;
            let column = [x.div_euclid(CHUNK_EDGE), z.div_euclid(CHUNK_EDGE)];
            let chunk = chunk_for_entity(&mut chunks, column)?;
            chunk.block_entities.push(BlockEntity {
                id: "game:chest".into(),
                position: chest.position,
                revision: chest.revision,
                items: chest
                    .items
                    .iter()
                    .enumerate()
                    .map(|(slot, item)| ItemStack {
                        slot: slot as u8,
                        id: crate::items::archive_key(&item.item_id, item.instance),
                        count: item.quantity,
                    })
                    .collect(),
            });
        }
        for item in items {
            let chunk = chunk_for_entity(&mut chunks, exa_protocol::column_at(item.position))?;
            chunk.entities.push(ItemEntity {
                id: item.id,
                position: item.position,
                item: crate::items::archive_key(&item.item_id, item.instance),
            });
        }
        chunks.sort_unstable_by_key(|c| (c.z_pos, c.x_pos));
        let value = Self {
            data_version: DATA_VERSION,
            size: [0, exa_protocol::WORLD_HEIGHT, 0],
            seed,
            generation,
            last_update: tick,
            chunks,
        };
        value.restore()?;
        Ok(value)
    }

    pub fn restore(&self) -> Result<RestoredChunks> {
        anyhow::ensure!(
            self.data_version == DATA_VERSION
                && self.size == [0, exa_protocol::WORLD_HEIGHT, 0]
                && self.last_update <= i64::MAX as u64,
            "unsupported chunk archive metadata"
        );
        anyhow::ensure!(
            uuid::Uuid::parse_str(&self.generation)?.to_string() == self.generation,
            "invalid chunk generation"
        );
        let mut terrain = Grid::unknown();
        let mut container_blocks = 0;
        let mut columns = HashSet::new();
        for chunk in &self.chunks {
            anyhow::ensure!(
                chunk.data_version == self.data_version
                    && chunk.status == "game:full"
                    && chunk.y_pos == 0
                    && chunk.last_update <= self.last_update,
                "invalid chunk metadata"
            );
            anyhow::ensure!(
                exa_protocol::valid_column([chunk.x_pos, chunk.z_pos])
                    && columns.insert((chunk.x_pos, chunk.z_pos)),
                "duplicate or invalid chunk position"
            );
            anyhow::ensure!(
                chunk.sections.len() == (self.size[1] / 16) as usize,
                "missing section"
            );
            let mut sections = HashSet::new();
            for section in &chunk.sections {
                anyhow::ensure!(
                    (0..self.size[1] / 16).contains(&section.y) && sections.insert(section.y),
                    "duplicate or invalid section Y"
                );
                let (blocks, count) = section.block_states.restore()?;
                container_blocks += count;
                anyhow::ensure!(
                    terrain.apply_owned_chunk(
                        [chunk.x_pos * 16, section.y * 16, chunk.z_pos * 16],
                        blocks
                    ),
                    "invalid decoded section"
                );
            }
        }
        let mut containers = Vec::new();
        let mut positions = HashSet::new();
        let mut items = Vec::new();
        let mut ids = HashSet::new();
        for chunk in &self.chunks {
            anyhow::ensure!(
                chunk.block_entities.len() <= (16 * 16 * self.size[1]) as usize
                    && chunk.entities.len() <= 100_000,
                "too many chunk entities"
            );
            for chest in &chunk.block_entities {
                anyhow::ensure!(
                    chest.id == "game:chest"
                        && chest.revision <= i64::MAX as u64
                        && chest.position[0].div_euclid(16) == chunk.x_pos
                        && chest.position[2].div_euclid(16) == chunk.z_pos
                        && positions.insert(chest.position)
                        && exa_protocol::container_block(terrain.get(chest.position)),
                    "invalid chest block entity"
                );
                anyhow::ensure!(
                    chest.items.len() <= CONTAINER_SLOTS,
                    "chest is over capacity"
                );
                let mut names = HashSet::new();
                let mut slots = HashSet::new();
                for item in &chest.items {
                    anyhow::ensure!(
                        (item.slot as usize) < chest.items.len()
                            && slots.insert(item.slot)
                            && names.insert(&item.id)
                            && !item.id.is_empty()
                            && item.id.len() <= exa_protocol::MAX_ITEM_KEY
                            && (1..=CONTAINER_STACK_LIMIT).contains(&item.count),
                        "invalid chest item"
                    );
                }
                let mut stacks = chest.items.clone();
                stacks.sort_by_key(|i| i.slot);
                containers.push(ContainerSnapshot {
                    position: chest.position,
                    revision: chest.revision,
                    items: stacks
                        .into_iter()
                        .map(|i| InventoryEntry {
                            instance: None,
                            item_id: i.id,
                            quantity: i.count,
                        })
                        .collect(),
                });
            }
            for item in &chunk.entities {
                anyhow::ensure!(
                    ids.insert(item.id)
                        && !item.item.is_empty()
                        && item.item.len() <= exa_protocol::MAX_ITEM_KEY
                        && exa_protocol::valid_position(item.position)
                        && (item.position[0] / 16.0).floor() as i32 == chunk.x_pos
                        && (item.position[2] / 16.0).floor() as i32 == chunk.z_pos,
                    "invalid ground item entity"
                );
                items.push(GroundItem3d {
                    instance: None,
                    id: item.id,
                    position: item.position,
                    item_id: item.item.clone(),
                });
            }
        }
        anyhow::ensure!(
            container_blocks == containers.len(),
            "chest voxel/entity count mismatch"
        );
        anyhow::ensure!(items.len() <= 100_000, "too many world items");
        containers.sort_by_key(|c| c.position);
        items.sort_by_key(|i| i.id);
        Ok(RestoredChunks {
            terrain,
            containers,
            items,
        })
    }
}

// The checkpoint writer can serialize immediately after capture's validation.
// Public archives have mutable fields and must be validated again when supplied separately.
pub(crate) fn capture_new(
    path: &Path,
    terrain: &Grid,
    containers: &BTreeMap<[i32; 3], ContainerSnapshot>,
    items: &[GroundItem3d],
    seed: u64,
    generation: String,
    tick: u64,
) -> Result<()> {
    let archive = ChunkArchive::capture(terrain, containers, items, seed, generation, tick)?;
    write_validated(path, &archive)
}

pub fn write_new(path: &Path, archive: &ChunkArchive) -> Result<()> {
    archive.restore()?;
    write_validated(path, archive)
}

fn write_validated(path: &Path, archive: &ChunkArchive) -> Result<()> {
    let bytes = rkyv::to_bytes::<Error>(archive).context("serialize chunks")?;
    archive_io::write_new(path, MAGIC, &bytes)
}

pub fn read(path: &Path) -> Result<ChunkArchive> {
    read_restored(path).map(|(archive, _)| archive)
}

pub(crate) fn read_restored(path: &Path) -> Result<(ChunkArchive, RestoredChunks)> {
    let map = MappedArchive::open(path, MAGIC)?;
    let archived = rkyv::access::<ArchivedChunkArchive, Error>(map.payload())
        .context("validate chunk archive bytes")?;
    let value = rkyv::deserialize::<ChunkArchive, Error>(archived).context("deserialize chunks")?;
    let restored = value.restore()?;
    Ok((value, restored))
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::CHEST;

    fn sample() -> ChunkArchive {
        let mut grid = Grid::empty();
        // Asymmetric coordinates catch X/Z swaps and Y-major indexing errors.
        for (p, block) in [
            ([1, 2, 3], 1),
            ([15, 15, 15], 3),
            ([16, 16, 17], 4),
            ([63, 31, 62], 7),
            ([32, 17, 48], CHEST),
        ] {
            grid.set(p, block);
        }
        let chest = ContainerSnapshot {
            position: [32, 17, 48],
            revision: 7,
            items: vec![InventoryEntry {
                instance: None,
                item_id: "exa:supplies".into(),
                quantity: 123,
            }],
        };
        ChunkArchive::capture(
            &grid,
            &BTreeMap::from([(chest.position, chest)]),
            &[GroundItem3d {
                instance: None,
                id: 17,
                position: [16.5, 18.0, 47.5],
                item_id: "legacy:Tool".into(),
            }],
            91,
            uuid::Uuid::new_v4().to_string(),
            123,
        )
        .unwrap()
    }

    #[test]
    fn chunk_mmap_roundtrip_preserves_coordinates_and_entities() {
        let archive = sample();
        let restored = archive.restore().unwrap();
        for (p, block) in [
            ([1, 2, 3], 1),
            ([15, 15, 15], 3),
            ([16, 16, 17], 4),
            ([63, 31, 62], 7),
            ([32, 17, 48], CHEST),
        ] {
            assert_eq!(restored.terrain.get(p), block);
        }
        assert_eq!(restored.terrain.get([3, 2, 1]), 0);
        assert_eq!(restored.containers[0].items[0].quantity, 123);
        assert_eq!(restored.items[0].position, [16.5, 18.0, 47.5]);
        let dir = crate::test_dir("chunk-tests");
        let path = dir.path().join("chunks.rkyv");
        write_new(&path, &archive).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.len() < restored.terrain.blocks.len() * 4096);
        assert_eq!(read(&path).unwrap(), archive);
        assert!(write_new(&path, &archive).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        for bad in [&bytes[..15], &bytes[..bytes.len() - 1]] {
            std::fs::write(&path, bad).unwrap();
            assert!(read(&path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bad);
        }
        let mut bad = bytes.clone();
        bad[16..].fill(255);
        std::fs::write(&path, &bad).unwrap();
        assert!(read(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bad);
    }

    #[test]
    fn invalid_or_missing_chunk_data_is_never_filled_with_air() {
        let original = sample();
        let mut bad = original.clone();
        for version in 1..DATA_VERSION {
            bad.data_version = version;
            assert!(bad.restore().is_err());
        }
        bad = original.clone();
        bad.chunks[1] = bad.chunks[0].clone();
        assert!(bad.restore().is_err());
        bad = original.clone();
        bad.chunks[0].sections.pop();
        assert!(bad.restore().is_err());
        bad = original.clone();
        bad.chunks[0].sections[1].y = 0;
        assert!(bad.restore().is_err());
        bad = original.clone();
        bad.chunks[0].sections[0].block_states.palette[0] = "unknown:block".into();
        assert!(bad.restore().is_err());
        bad = original.clone();
        bad.chunks[0].sections[0]
            .block_states
            .palette
            .push("game:air".into());
        assert!(bad.restore().is_err());
        bad = original.clone();
        bad.data_version += 1;
        assert!(bad.restore().is_err());
        bad = original.clone();
        bad.chunks[14].block_entities.clear();
        assert!(bad.restore().is_err());
        bad = original.clone();
        bad.chunks[14].block_entities[0].items[0].slot = 1;
        assert!(bad.restore().is_err());
        bad = original;
        bad.chunks[9].entities[0].position[0] = 32.0;
        assert!(bad.restore().is_err());
    }
}
