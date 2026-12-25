//! An immutable v15 region index and v3 chunk archives. The manifest rename is
//! the only commit point. The writer cache is never locked by the tick loop.
mod dismount;
mod sequence;
use super::*;
use crate::{
    archive_io::{self, MappedArchive},
    chunk_data::{self, ChunkArchive, RestoredChunks},
    entity_data::{self, EntityArchive, EntityData},
    frontier_data as fd,
    industry_data::{self, ExchangeLedger, IndustryArchive},
    player_data::{self, PlayerArchive},
};
use exa_simulation::grid::Section;
use rkyv::rancor::Error;
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, Weak,
    },
};

pub(super) const WORLD_VERSION: u32 = 29;
const INDEX_MAGIC: &[u8; 8] = b"DNGREG01";
pub(super) const LEGACY_ARCHIVES: [&str; 4] = ["chunks", "players", "entities", "industry"];
const FRONTIER: &str = "frontier";
type Region = [i32; 2];

/// Pair a downgraded manifest with the actual rkyv layout used in worlds 14–27.
/// Return the original bytes for tests that also exercise the current version.
#[cfg(test)]
pub(super) fn v7_fixture(path: &Path, save: &Save) -> (PathBuf, Vec<u8>) {
    let ip = archive_path(path, "industry", save.industry_archive.as_ref().unwrap());
    let bytes = fs::read(&ip).unwrap();
    let current = industry_data::read(&ip).unwrap();
    fs::remove_file(&ip).unwrap();
    industry_data::write_v7_fixture(&ip, current).unwrap();
    (ip, bytes)
}

/// Worlds 27 and 28 have the same fifteen manifest slots. Their industrial
/// payloads differ, so v27 callers must also install the v7 fixture.
#[cfg(test)]
pub(super) fn legacy_manifest(path: &Path, version: u32) {
    assert!(matches!(version, 27 | 28));
    let current = fs::read(path).unwrap();
    let mut save: Save = rmp_serde::from_slice(&current[8..]).unwrap();
    assert!(save.towns.is_some());
    save.version = version;
    save.frontier = None;
    let mut bytes = b"DNG3D001".to_vec();
    bytes.extend(rmp_serde::to_vec(&save).unwrap());
    assert_eq!(&bytes[8..10], &[0x9f, version as u8]);
    fs::write(path, bytes).unwrap();
}

fn region(column: [i32; 2]) -> Region {
    column.map(|c| c.div_euclid(16))
}

#[derive(rkyv::Archive, rkyv::Serialize, rkyv::Deserialize, Clone)]
struct Reference {
    key: Region,
    generation: String,
    tick: u64,
}

impl Reference {
    fn path(&self, path: &Path) -> PathBuf {
        let [x, z] = self.key;
        path.with_extension("chunks")
            .join(format!("r-{x}-{z}-{}.rkyv", self.generation))
    }
}

#[derive(rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
struct Index {
    seed: u64,
    tick: u64,
    generation: String,
    regions: Vec<Reference>,
}

fn archive_path(path: &Path, extension: &str, generation: &str) -> PathBuf {
    path.with_extension(extension)
        .join(format!("{generation}.rkyv"))
}

fn read_index(path: &Path, generation: &str) -> Result<Index> {
    let file = MappedArchive::open(&archive_path(path, "chunks", generation), INDEX_MAGIC)?;
    let index = rkyv::from_bytes::<Index, Error>(file.payload()).context("decode region index")?;
    anyhow::ensure!(
        index.generation == generation && index.tick <= i64::MAX as u64,
        "region index identity mismatch"
    );
    Ok(index)
}

#[cfg(test)]
pub(super) fn region_path(path: &Path, generation: &str, key: Region) -> PathBuf {
    read_index(path, generation)
        .unwrap()
        .regions
        .into_iter()
        .find(|r| r.key == key)
        .unwrap()
        .path(path)
}

struct RegionData {
    terrain: Grid,
    containers: BTreeMap<[i32; 3], ContainerSnapshot>,
    items: Vec<GroundItem3d>,
}

impl RegionData {
    fn empty() -> Self {
        Self {
            terrain: Grid::unknown(),
            containers: BTreeMap::new(),
            items: vec![],
        }
    }

    fn unchanged(&self, old: &Self) -> bool {
        self.items == old.items
            && self.containers == old.containers
            && self.terrain.blocks.len() == old.terrain.blocks.len()
            && self.terrain.blocks.iter().zip(&old.terrain.blocks).all(
                |((key, blocks), (other_key, other))| {
                    key == other_key && (Arc::ptr_eq(blocks, other) || blocks == other)
                },
            )
    }
}

struct CachedRegion {
    reference: Reference,
    data: RegionData,
    length: u64,
    modified: std::time::SystemTime,
}

impl CachedRegion {
    fn new(path: &Path, reference: Reference, data: RegionData) -> Result<Self> {
        let meta = fs::symlink_metadata(reference.path(path))?;
        anyhow::ensure!(meta.is_file(), "not a regular region archive");
        Ok(Self {
            reference,
            data,
            length: meta.len(),
            modified: meta.modified()?,
        })
    }

    fn verify(&self, path: &Path) -> Result<()> {
        let meta = fs::symlink_metadata(self.reference.path(path))?;
        anyhow::ensure!(
            meta.is_file() && meta.len() == self.length && meta.modified()? == self.modified,
            "region archive changed outside world session"
        );
        Ok(())
    }
}

struct Committed {
    path: PathBuf,
    manifest: Vec<u8>,
    owns_frontier: bool,
    generation: String,
    seed: u64,
    regions: BTreeMap<Region, CachedRegion>,
    sequence: u64,
}

#[derive(Default, Clone)]
pub(super) struct Checkpoints {
    next: Arc<AtomicU64>,
    committed: Arc<Mutex<Option<Committed>>>,
    // At most the latest committed set of replacements. Not the writer lock.
    cooling: Arc<Mutex<Vec<Replacement>>>,
}

const COOL_PER_TICK: usize = 64;

struct Replacement {
    origin: [i32; 3],
    original: Weak<Section>,
    packed: Arc<Section>,
}

impl VoxelWorld {
    pub(super) fn cool_saved_sections(&mut self) {
        let Ok(mut pending) = self.checkpoints.cooling.try_lock() else {
            return;
        };
        for _ in 0..COOL_PER_TICK {
            let Some(replacement) = pending.pop() else {
                break;
            };
            let Some(live) = self.terrain.blocks.get_mut(&replacement.origin) else {
                continue;
            };
            // An edit through Arc::make_mut dissociates the Weak even when the
            // world is the only strong owner. Replacing a column also invalidates it.
            if replacement
                .original
                .upgrade()
                .is_some_and(|old| Arc::ptr_eq(&old, live))
            {
                *live = replacement.packed;
            }
        }
        if pending.is_empty() && pending.capacity() != 0 {
            *pending = Vec::new();
        }
    }
}

pub(super) fn load(
    path: &Path,
    generation: &str,
    seed: u64,
    manifest: &[u8],
    owns_frontier: bool,
) -> Result<(RestoredChunks, u64, Checkpoints)> {
    let index = read_index(path, generation)?;
    anyhow::ensure!(index.seed == seed, "region index seed mismatch");
    let mut regions = BTreeMap::new();
    let mut decoded = RestoredChunks {
        terrain: Grid::unknown(),
        containers: vec![],
        items: vec![],
    };
    for reference in index.regions {
        let key = reference.key;
        anyhow::ensure!(
            !regions.contains_key(&key)
                && reference.tick <= index.tick
                && uuid::Uuid::parse_str(&reference.generation)?.to_string()
                    == reference.generation,
            "invalid region reference"
        );
        let archive = chunk_data::read(&reference.path(path))?;
        anyhow::ensure!(
            archive.data_version == chunk_data::DATA_VERSION
                && archive.seed == seed
                && archive.generation == reference.generation
                && archive.last_update == reference.tick
                && !archive.chunks.is_empty()
                && archive
                    .chunks
                    .iter()
                    .all(|c| region([c.x_pos, c.z_pos]) == key),
            "region identity or placement mismatch"
        );
        let mut part = archive.restore()?;
        // Release each validated region's 4 KiB arrays before reading the next.
        // Both the world and the checkpoint cache share these immutable copies.
        for section in part.terrain.blocks.values_mut() {
            if let Some(packed) = section.compact() {
                *section = Arc::new(packed);
            }
        }
        decoded.terrain.blocks.extend(part.terrain.blocks.clone());
        decoded.containers.extend(part.containers.iter().cloned());
        decoded.items.extend(part.items.iter().cloned());
        anyhow::ensure!(decoded.items.len() <= 100_000, "too many world items");
        let data = RegionData {
            terrain: part.terrain,
            containers: part
                .containers
                .into_iter()
                .map(|c| (c.position, c))
                .collect(),
            items: part.items,
        };
        regions.insert(key, CachedRegion::new(path, reference, data)?);
    }
    decoded.containers.sort_by_key(|c| c.position);
    decoded.items.sort_by_key(|i| i.id);
    let committed = Committed {
        path: path.into(),
        manifest: manifest.to_vec(),
        owns_frontier,
        generation: generation.into(),
        seed,
        regions,
        sequence: 0,
    };
    let checkpoints = Checkpoints {
        committed: Arc::new(Mutex::new(Some(committed))),
        ..Default::default()
    };
    Ok((decoded, index.tick, checkpoints))
}

/// Owned facts for one simulation instant. All filesystem access, region
/// partitioning, palettization and consistency checks run on the writer.
pub struct Checkpoint {
    towns: terrain::towns::Snapshot,
    survival: Option<survival::SurvivalArchive>,
    frontier: fd::Data,
    walking: Vec<[f32; 3]>,
    guest_items: Vec<InventoryEntry>,
    mode: GameMode,
    clock: WorldClock,
    path: PathBuf,
    tick: u64,
    seed: u64,
    terrain: Grid,
    containers: BTreeMap<[i32; 3], ContainerSnapshot>,
    items: Vec<GroundItem3d>,
    players: PlayerArchive,
    entities: Vec<EntityData>,
    industry_revision: u64,
    next_equipment_id: u64,
    ledger: ExchangeLedger,
    checkpoints: Checkpoints,
    sequence: u64,
}

impl VoxelWorld {
    pub(super) fn load_frontier_checkpoint(
        &mut self,
        path: &Path,
        reference: FrontierReference,
    ) -> Result<()> {
        let expected = fd::Checkpoint {
            generation: &reference.generation,
            seed: self.world_seed,
            world_tick: self.tick,
            clock: self.clock,
            mode: self.mode,
            counts: reference.counts,
        };
        let data = fd::read(&archive_path(path, FRONTIER, expected.generation), expected)
            .context("read frontier checkpoint")?;
        let entities = self.captured_entities()?;
        self.frontier = fd::WorldFacts {
            terrain: &self.terrain,
            lives: &self.survival.lives,
            entities: &entities,
            instances: &mut self.restored_instances,
        }
        .restore(expected, data, self.saved_players.values())?;
        Ok(())
    }

    fn snapshot_for(&self, path: &Path) -> Result<Checkpoint> {
        let (players, walking) = self.checkpoint_players()?;
        let survival = self.captured_survival();
        let frontier = self.captured_frontier(survival.as_ref())?;
        Ok(Checkpoint {
            towns: self.towns.snapshot(),
            survival,
            frontier,
            walking,
            // Guests have no PlayerData, but their tools are still in use this frame.
            guest_items: self
                .players
                .values()
                .filter(|p| p.profile.uuid.is_none())
                .flat_map(|p| p.character.inventory.slots.iter().flatten().cloned())
                .collect(),
            mode: self.mode,
            clock: self.clock,
            path: path.into(),
            tick: self.tick,
            seed: self.world_seed,
            terrain: self.terrain.clone(),
            containers: self.containers.clone(),
            items: self.ground.items().to_vec(),
            players,
            entities: self.captured_entities()?,
            industry_revision: self.industry.revision(),
            next_equipment_id: self.industry.next_equipment_id(),
            ledger: self.industry.ledger(),
            checkpoints: self.checkpoints.clone(),
            sequence: self.checkpoints.next.fetch_add(1, Ordering::Relaxed) + 1,
        })
    }

    pub fn checkpoint_snapshot(&self) -> Result<Option<Checkpoint>> {
        self.save_path
            .as_deref()
            .map(|path| self.snapshot_for(path))
            .transpose()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        self.snapshot_for(path)?.write()
    }
}

// Only remove files our own create_new calls have successfully created.
// Never enumerate the save directory or infer ownership from filename patterns.
#[derive(Default)]
struct Pending(Vec<PathBuf>);

fn retire(path: &Path) {
    if let Err(error) = fs::remove_file(path) {
        tracing::warn!(?path, %error, "could not retire unused checkpoint file");
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        for file in &self.0 {
            retire(file);
        }
    }
}

impl Committed {
    fn retire_obsolete(&self, current: &Self) {
        for extension in LEGACY_ARCHIVES {
            retire(&archive_path(&self.path, extension, &self.generation));
        }
        if self.owns_frontier {
            retire(&archive_path(&self.path, FRONTIER, &self.generation));
        }
        for (key, old) in &self.regions {
            if current
                .regions
                .get(key)
                .is_none_or(|new| new.reference.generation != old.reference.generation)
            {
                retire(&old.reference.path(&self.path));
            }
        }
    }
}

impl Checkpoint {
    fn external_instances(&self) -> Result<crate::items::InstanceCheck> {
        // Validate all owners together, including offline players and unchanged regions.
        self.players.validate()?;
        let mut instances = crate::items::InstanceCheck::default();
        for item in self.players.players.iter().flat_map(|p| &p.inventory) {
            let (id, instance) = crate::items::split_key(&item.id)?;
            instances.check(id, item.count, instance)?;
        }
        for item in self
            .containers
            .values()
            .flat_map(|c| &c.items)
            .chain(&self.guest_items)
        {
            instances.check(&item.item_id, item.quantity, item.instance)?;
        }
        for item in &self.items {
            instances.check(&item.item_id, 1, item.instance)?;
        }
        if let Some(survival) = &self.survival {
            survival.validate(
                self.players.players.iter(),
                self.clock,
                &mut instances,
                WORLD_VERSION,
            )?;
        }
        Ok(instances)
    }

    pub fn write(self) -> Result<()> {
        let mut instances = self.external_instances()?;
        let path = &self.path;
        let mut writer = self
            .checkpoints
            .committed
            .lock()
            .map_err(|_| anyhow::anyhow!("checkpoint writer poisoned"))?;
        /* Apply the strict session-wide sequence check before filtering by path.
         * Origin Rust: if let Some(old) = writer.as_ref() {
         *             anyhow::ensure!(old.sequence < self.sequence, "stale checkpoint");
         *         }
         */
        anyhow::ensure!(
            sequence::newer(writer.as_ref().map(|old| old.sequence), self.sequence),
            "stale checkpoint"
        );
        let previous = writer.as_ref().filter(|old| old.path == *path);
        if let Some(old) = previous {
            anyhow::ensure!(
                old.seed == self.seed && fs::read(path)? == old.manifest,
                "world manifest changed outside session"
            );
        }
        let generation = uuid::Uuid::new_v4().to_string();
        let empty = BTreeMap::new();
        let expected = fd::Checkpoint {
            generation: &generation,
            seed: self.seed,
            world_tick: self.tick,
            clock: self.clock,
            mode: self.mode,
            counts: self.frontier.counts()?,
        };
        fd::WorldFacts {
            terrain: &self.terrain,
            lives: self.survival.as_ref().map_or(&empty, |s| &s.lives),
            entities: &self.entities,
            instances: &mut instances,
        }
        .audit(
            expected,
            &self.frontier,
            &self.players.players,
            &self.walking,
        )?;
        let columns = self.terrain.columns();
        let entities = EntityArchive::capture_columns(
            self.entities,
            self.seed,
            generation.clone(),
            self.tick,
            columns.clone(),
        )?;
        let industry = IndustryArchive::capture(
            &self.terrain,
            self.seed,
            self.tick,
            generation.clone(),
            self.industry_revision,
            self.next_equipment_id,
            self.ledger,
        )?;
        let mut partitions = BTreeMap::new();
        for (origin, blocks) in self.terrain.blocks {
            let key = region([origin[0].div_euclid(16), origin[2].div_euclid(16)]);
            anyhow::ensure!(
                valid_voxel(origin) && origin.iter().all(|v| v.rem_euclid(16) == 0),
                "invalid section origin"
            );
            partitions
                .entry(key)
                .or_insert_with(RegionData::empty)
                .terrain
                .blocks
                .insert(origin, blocks);
        }
        for (pos, container) in self.containers {
            anyhow::ensure!(pos == container.position, "container key mismatch");
            let key = region([pos[0].div_euclid(16), pos[2].div_euclid(16)]);
            partitions
                .get_mut(&key)
                .context("container outside world")?
                .containers
                .insert(pos, container);
        }
        let mut ids = BTreeSet::new();
        anyhow::ensure!(self.items.len() <= 100_000, "too many world items");
        for item in self.items {
            anyhow::ensure!(ids.insert(item.id), "duplicate ground item");
            partitions
                .get_mut(&region(column_at(item.position)))
                .context("item outside world")?
                .items
                .push(item);
        }

        for extension in LEGACY_ARCHIVES {
            fs::create_dir_all(path.with_extension(extension))?;
        }
        let temp = path.with_extension("tmp");
        let mut pending = Pending::default();
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .context("create checkpoint temporary manifest")?;
        pending.0.push(temp.clone());
        let mut regions = BTreeMap::new();
        let mut cooling = Vec::new();
        for (key, mut data) in partitions {
            data.items.sort_by_key(|i| i.id);
            let old = previous.and_then(|c| c.regions.get(&key));
            let reference = if let Some(cached) = old.filter(|c| data.unchanged(&c.data)) {
                cached.verify(path)?;
                cached.reference.clone()
            } else {
                let reference = Reference {
                    key,
                    generation: generation.clone(),
                    tick: self.tick,
                };
                let archive = ChunkArchive::capture(
                    &data.terrain,
                    &data.containers,
                    &data.items,
                    self.seed,
                    generation.clone(),
                    self.tick,
                )?;
                let dest = reference.path(path);
                chunk_data::write_new(&dest, &archive)?;
                pending.0.push(dest);
                reference
            };
            for (&origin, section) in &mut data.terrain.blocks {
                if section.is_compact() {
                    continue;
                }
                let original = Arc::downgrade(section);
                let cached = old
                    .and_then(|c| c.data.terrain.blocks.get(&origin))
                    .filter(|old| old.as_ref() == section.as_ref());
                if let Some(packed) = cached {
                    *section = Arc::clone(packed);
                } else if let Some(packed) = section.compact() {
                    *section = Arc::new(packed);
                }
                cooling.push(Replacement {
                    origin,
                    original,
                    packed: Arc::clone(section),
                });
            }
            regions.insert(key, CachedRegion::new(path, reference, data)?);
        }
        let index = Index {
            seed: self.seed,
            generation: generation.clone(),
            tick: self.tick,
            regions: regions.values().map(|r| r.reference.clone()).collect(),
        };
        let bytes = rkyv::to_bytes::<Error>(&index).context("serialize region index")?;
        let chunks = archive_path(path, "chunks", &generation);
        archive_io::write_new(&chunks, INDEX_MAGIC, &bytes)?;
        pending.0.push(chunks);
        let players = archive_path(path, "players", &generation);
        player_data::write_new(&players, &self.players)?;
        pending.0.push(players);
        let actors = archive_path(path, "entities", &generation);
        entity_data::write_new(&actors, &entities)?;
        pending.0.push(actors);
        let devices = archive_path(path, "industry", &generation);
        industry_data::write_new(&devices, &industry)?;
        pending.0.push(devices);

        fs::create_dir_all(path.with_extension(FRONTIER)).context("create frontier directory")?;
        let frontier = archive_path(path, FRONTIER, &generation);
        fd::write_new(&frontier, expected, &self.frontier)?;
        pending.0.push(frontier);

        let saved = Save {
            version: WORLD_VERSION,
            frontier: Some(FrontierReference {
                generation: generation.clone(),
                counts: expected.counts,
            }),
            towns: Some(self.towns.archive(self.seed)),
            survival: self.survival,
            mode: Some(self.mode),
            clock: Some(self.clock),
            size: [0, WORLD_HEIGHT, 0],
            generated_columns: Some(columns.into_iter().collect()),
            seed: self.seed,
            blocks: vec![],
            containers: vec![],
            chunk_archive: Some(generation.clone()),
            entity_archive: Some(generation.clone()),
            industry_archive: Some(generation.clone()),
            player_archive: Some(generation.clone()),
            items: None,
        };
        let mut manifest = b"DNG3D001".to_vec();
        manifest.extend(rmp_serde::to_vec(&saved)?);
        file.write_all(&manifest)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path).context("replace 3D save")?;
        pending.0.clear();
        let committed = Committed {
            path: path.clone(),
            generation,
            manifest,
            owns_frontier: true,
            seed: self.seed,
            regions,
            sequence: self.sequence,
        };
        if let Some(old) = previous {
            old.retire_obsolete(&committed);
        }
        *writer = Some(committed);
        // Publish only after the rename. Superseded work is discarded here on
        // the worker thread, never as an unbounded step of the simulation.
        if let Ok(mut next) = self.checkpoints.cooling.lock() {
            let previous = std::mem::replace(&mut *next, cooling);
            drop(next);
            drop(previous);
        }
        Ok(())
    }
}

#[cfg(test)]
mod v29;

#[cfg(test)]
mod tests {
    use super::*;

    fn directory() -> tempfile::TempDir {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/region-tests");
        fs::create_dir_all(&root).unwrap();
        tempfile::tempdir_in(root).unwrap()
    }

    fn generation(path: &Path) -> String {
        let save: Save = rmp_serde::from_slice(&fs::read(path).unwrap()[8..]).unwrap();
        assert_eq!(save.version, WORLD_VERSION);
        save.chunk_archive.unwrap()
    }

    #[test]
    fn cooling_is_bounded_and_never_resurrects_replaced_sections() {
        let dir = directory();
        let path = dir.path().join("world.bin");
        let mut world = VoxelWorld::fixture(87);
        let edited = [0, 112, 0];
        let replaced = [0, 112, 16];
        let retained = [0, 112, 32];
        let original = Arc::downgrade(&world.terrain.blocks[&retained]);
        let total = world.terrain.blocks.len();
        assert!(total > COOL_PER_TICK);
        let compact_count =
            |w: &VoxelWorld| w.terrain.blocks.values().filter(|s| s.is_compact()).count();
        world.save(&path).unwrap();
        assert_eq!(compact_count(&world), 0);
        assert_eq!(Arc::strong_count(&world.terrain.blocks[&edited]), 1);
        let old = Arc::downgrade(&world.terrain.blocks[&edited]);
        world.terrain.set(edited, PLANK);
        assert!(old.upgrade().is_none());
        assert!(world.terrain.apply_chunk(replaced, &vec![STONE; 4096]));

        let shared = world.checkpoints.clone();
        let publication = shared.cooling.lock().unwrap();
        world.cool_saved_sections();
        assert_eq!(compact_count(&world), 0);
        drop(publication);
        let writer = shared.committed.lock().unwrap();
        world.cool_saved_sections();
        assert!((1..=COOL_PER_TICK).contains(&compact_count(&world)));
        for _ in 1..total.div_ceil(COOL_PER_TICK) {
            world.cool_saved_sections();
        }
        assert_eq!(compact_count(&world), total - 2);
        assert!(original.upgrade().is_none());
        assert_eq!(world.terrain.get(edited), PLANK);
        assert_eq!(world.terrain.get(replaced), STONE);
        assert_eq!(world.terrain.chunk(replaced), vec![STONE; 4096]);
        drop(writer);

        world.save(&path).unwrap();
        world.cool_saved_sections();
        assert_eq!(compact_count(&world), total);
        let mut loaded = VoxelWorld::load(&path).unwrap();
        assert_eq!(loaded.terrain, world.terrain);
        assert_eq!(compact_count(&loaded), total);
        assert!(loaded.terrain.solid(edited));
        assert_eq!(loaded.terrain.chunk(replaced), vec![STONE; 4096]);
        loaded.terrain.set(edited, AIR);
        assert_eq!(compact_count(&loaded), total - 1);
        assert!(!loaded.terrain.solid(edited));
        assert_eq!(world.terrain.get(edited), PLANK);
        loaded.save(&path).unwrap();
        assert_eq!(VoxelWorld::load(&path).unwrap().terrain, loaded.terrain);
    }

    #[test]
    fn failed_checkpoint_cannot_publish_new_cold_sections() {
        let dir = directory();
        let path = dir.path().join("world.bin");
        let mut world = VoxelWorld::fixture(87);
        world.save(&path).unwrap();
        let original = generation(&path);
        let pos = [0, 112, 0];
        world.terrain.set(pos, PLANK);
        // A late validation error in another region must discard the whole batch.
        terrain::ensure_column(&mut world.terrain, 87, [16, 16]).unwrap();
        world.terrain.set([256, 112, 256], 255);
        assert!(world.save(&path).is_err());
        assert_eq!(generation(&path), original);
        for _ in 0..world.terrain.blocks.len().div_ceil(COOL_PER_TICK) {
            world.cool_saved_sections();
        }
        assert!(!world.terrain.blocks[&pos].is_compact());
        assert_eq!(world.terrain.get(pos), PLANK);
        let loaded = VoxelWorld::load(&path).unwrap();
        assert_eq!(loaded.terrain.get(pos), AIR);
        assert!(!loaded.terrain.has_column([16, 16]));
    }

    #[test]
    fn v15_regional_save_gets_a_fresh_calendar_and_independent_backup() {
        let dir = directory();
        let path = dir.path().join("world.bin");
        let mut world = VoxelWorld::fixture(87);
        world.tick = 1234;
        world.ground.items_for_test_mut()[0].item_id = "Field supplies".into();
        world.save(&path).unwrap();
        let bytes = fs::read(&path).unwrap();
        let saved: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        v7_fixture(&path, &saved);
        // Exact positional MessagePack layout before the two new fields.
        let mut legacy = b"DNG3D001".to_vec();
        legacy.extend(
            rmp_serde::to_vec(&(
                15u32,
                saved.size,
                saved.seed,
                saved.blocks,
                saved.containers,
                saved.player_archive,
                saved.items,
                saved.chunk_archive,
                saved.entity_archive,
                saved.generated_columns,
                saved.industry_archive,
            ))
            .unwrap(),
        );
        fs::write(&path, &legacy).unwrap();
        let migrated = VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap();
        assert_eq!(migrated.tick, 1234);
        assert_eq!(migrated.clock(), WorldClock::default());
        assert_eq!(migrated.mode(), GameMode::Sandbox);
        assert_eq!(fs::read(&path).unwrap(), legacy);
        let old_regions: Vec<_> = fs::read_dir(path.with_extension("chunks"))
            .unwrap()
            .map(|entry| {
                let file = entry.unwrap();
                (file.file_name(), fs::read(file.path()).unwrap())
            })
            .collect();
        migrated.save(&path).unwrap();
        generation(&path);
        for (name, original) in old_regions {
            let backup = path.with_extension("v15.bak.chunks").join(name);
            assert_eq!(fs::read(backup).unwrap(), original);
        }
        assert_eq!(fs::read(path.with_extension("v15.bak")).unwrap(), legacy);
        assert_eq!(VoxelWorld::load(&path).unwrap().terrain, world.terrain);
    }

    // v16–18 end at clock, before survival, towns and frontier existed.
    fn pre_survival(s: &Save, version: u32) -> Vec<u8> {
        let mut bytes = b"DNG3D001".to_vec();
        bytes.extend(
            rmp_serde::to_vec(&(
                version,
                s.size,
                s.seed,
                &s.blocks,
                &s.containers,
                &s.player_archive,
                &s.items,
                &s.chunk_archive,
                &s.entity_archive,
                &s.generated_columns,
                &s.industry_archive,
                s.mode,
                s.clock,
            ))
            .unwrap(),
        );
        assert_eq!(bytes[8], 0x9d);
        bytes
    }

    #[test]
    fn v18_survival_preserves_tool_and_clock_and_migrates_to_first_life() {
        let dir = directory();
        let path = dir.path().join("world.bin");
        let mut w = VoxelWorld::fixture(3);
        w.mode = GameMode::Survival;
        let (tx, _rx) = mpsc::channel(128);
        w.register_profile(1, [1; 16], "One".into(), tx.clone())
            .unwrap();
        w.players.get_mut(&1).unwrap().character.inventory.slots[1..].fill(None);
        w.tick();
        let old = w.players[&1].character.inventory.clone();
        w.save(&path).unwrap();
        let save: Save = rmp_serde::from_slice(&fs::read(&path).unwrap()[8..]).unwrap();
        v7_fixture(&path, &save);
        let bytes = pre_survival(&save, 18);
        fs::write(&path, &bytes).unwrap();
        let mut loaded = VoxelWorld::load(&path).unwrap();
        assert_eq!(loaded.clock, w.clock);
        assert_eq!(fs::read(path.with_extension("v18.bak")).unwrap(), bytes);
        loaded
            .register_profile(2, [1; 16], "Two".into(), tx)
            .unwrap();
        assert_eq!(loaded.players[&2].character.inventory, old);
        assert_eq!(loaded.players[&2].character.life, CharacterLife::default());
        loaded.save(&path).unwrap();
        generation(&path);
        VoxelWorld::load(&path).unwrap();
    }

    #[test]
    fn v17_migration_preserves_existing_survival_characters_and_ordinary_items() {
        let dir = directory();
        let path = dir.path().join("world.bin");
        let mut world = VoxelWorld::fixture(5);
        let (tx, _rx) = mpsc::channel(64);
        world
            .register_profile(1, [7; 16], "Alice".into(), tx.clone())
            .unwrap();
        world.pickup_item(1, 0);
        let original = world.players[&1].character.inventory.slots.clone();
        world.save(&path).unwrap();
        let mut saved: Save = rmp_serde::from_slice(&fs::read(&path).unwrap()[8..]).unwrap();
        v7_fixture(&path, &saved);
        saved.mode = Some(GameMode::Survival);
        let bytes = pre_survival(&saved, 17);
        fs::write(&path, &bytes).unwrap();
        let mut migrated = VoxelWorld::load(&path).unwrap();
        assert_eq!(fs::read(path.with_extension("v17.bak")).unwrap(), bytes);
        migrated
            .register_profile(1, [7; 16], "Alice".into(), tx.clone())
            .unwrap();
        assert_eq!(migrated.players[&1].character.inventory.slots, original);
        migrated
            .register_profile(2, [8; 16], "Bob".into(), tx)
            .unwrap();
        assert_eq!(
            migrated.players[&2].character.inventory.slots[0]
                .as_ref()
                .unwrap()
                .item_id,
            CROWBAR
        );
        migrated.save(&path).unwrap();
        generation(&path);
        VoxelWorld::load(&path).unwrap();
    }

    #[test]
    fn v16_migrates_all_item_owners_once_and_keeps_unknown_names_inert() {
        let dir = directory();
        let path = dir.path().join("world.bin");
        let mut w = VoxelWorld::fixture(13);
        w.mode = GameMode::Survival;
        w.tick = 100;
        w.clock.advance_tick();
        let (tx, _rx) = mpsc::channel(16);
        w.register_profile(1, [8; 16], "offline".into(), tx.clone())
            .unwrap();
        // v16 predated starter tools and provisions.
        w.players
            .get_mut(&1)
            .unwrap()
            .character
            .inventory
            .slots
            .fill(None);
        w.players.get_mut(&1).unwrap().character.inventory.slots[35] = Some(InventoryEntry {
            instance: None,
            item_id: "管道".into(),
            quantity: 7,
        });
        w.unregister_player(1);
        let chest = [26, 7, 30];
        w.containers.get_mut(&chest).unwrap().items = ["石块", "exa:stone", &"x".repeat(128)]
            .into_iter()
            .map(|name| InventoryEntry {
                instance: None,
                item_id: name.into(),
                quantity: 999,
            })
            .collect();
        w.ground.items_for_test_mut()[0].item_id = "Field supplies".into();
        w.save(&path).unwrap();
        let old: Save = rmp_serde::from_slice(&fs::read(&path).unwrap()[8..]).unwrap();
        v7_fixture(&path, &old);
        let bytes = pre_survival(&old, 16);
        fs::write(&path, &bytes).unwrap();
        let upgraded = VoxelWorld::load(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(upgraded.saved_players[&[8; 16]].inventory[0].id, PIPE_ITEM);
        upgraded.save(&path).unwrap();
        assert_eq!(fs::read(path.with_extension("v16.bak")).unwrap(), bytes);
        let mut reloaded = VoxelWorld::load(&path).unwrap();
        assert_eq!(reloaded.mode, w.mode);
        assert_eq!(reloaded.clock, w.clock);
        assert_eq!(reloaded.ground.items()[0].item_id, FIELD_SUPPLIES);
        assert_eq!(reloaded.containers, upgraded.containers);
        let items = &reloaded.containers[&chest].items;
        assert_eq!(items[0].item_id, "exa:stone");
        assert_eq!(items[0].quantity, 999);
        assert_eq!(items[1].item_id, "legacy:exa:stone");
        assert_eq!(reloaded.registry.item_block(&items[1].item_id), None);
        assert_eq!(
            reloaded.registry.display_name(&items[2].item_id),
            "x".repeat(128)
        );
        reloaded
            .register_profile(2, [8; 16], "renamed".into(), tx)
            .unwrap();
        let pipe = reloaded.players[&2].character.inventory.slots[35]
            .as_ref()
            .unwrap();
        assert_eq!((pipe.item_id.as_str(), pipe.quantity), (PIPE_ITEM, 7));
    }

    #[test]
    fn previously_unknown_furniture_names_remain_inert_in_world_24() {
        let dir = directory();
        let path = dir.path().join("world3d.bin");
        let mut w = VoxelWorld::fixture(87);
        let (tx, _rx) = mpsc::channel(512);
        w.register_profile(1, [8; 16], "Test".into(), tx).unwrap();
        let unknown = InventoryEntry {
            instance: None,
            item_id: "exa:bed".into(),
            quantity: ITEM_STACK_LIMIT,
        };
        w.players.get_mut(&1).unwrap().character.inventory.slots[0] = Some(unknown.clone());
        w.containers.get_mut(&[26, 7, 30]).unwrap().items = vec![unknown.clone()];
        w.ground.items_for_test_mut()[0].item_id = unknown.item_id.clone();
        w.save(&path).unwrap();
        let mut bytes = fs::read(&path).unwrap();
        let mut legacy: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        v7_fixture(&path, &legacy);
        legacy.version = 24;
        legacy.frontier = None;
        legacy.towns = None;
        bytes.truncate(8);
        bytes.extend(rmp_serde::to_vec(&legacy).unwrap());
        fs::write(&path, &bytes).unwrap();
        let migrated = VoxelWorld::load(&path).unwrap();
        migrated.save(&path).unwrap();
        assert_eq!(fs::read(path.with_extension("v24.bak")).unwrap(), bytes);
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.ground.items()[0].item_id, unknown.item_id);
        assert_eq!(
            restored.saved_players[&[8; 16]].inventory[0].count,
            ITEM_STACK_LIMIT
        );
        assert_eq!(restored.registry.item_block(&unknown.item_id), None);
        assert_eq!(restored.containers[&[26, 7, 30]].items, [unknown]);
        assert!(!ItemRegistry::valid_saved_id("exa:furniture/bed_nx"));
        assert!(!ItemRegistry::valid_saved_id("exa:furniture/unknown"));
        assert_eq!(
            restored.registry.item_block("exa:furniture/bed"),
            Some(FurnitureKind::Bed.block(FurnitureFacing::PosZ))
        );
    }

    #[test]
    fn calendar_pauses_with_npcs_and_preserves_fractional_seconds() {
        let dir = directory();
        let path = dir.path().join("world.bin");
        let mut w = VoxelWorld::fixture(87);
        w.mode = GameMode::Survival;
        let (tx, _rx) = mpsc::channel(1024);
        w.register_profile(1, [1; 16], "Calendar".into(), tx.clone())
            .unwrap();
        for _ in 0..29 {
            w.tick();
        }
        w.unregister_player(1);
        let npcs = w.captured_entities().unwrap();
        for _ in 0..40 {
            w.tick();
        }
        assert_eq!(w.tick, 29);
        assert_eq!(w.clock().elapsed_ticks(), 29);
        assert_eq!(npcs, w.captured_entities().unwrap());
        w.save(&path).unwrap();
        let mut loaded = VoxelWorld::load(&path).unwrap();
        assert_eq!(loaded.mode(), GameMode::Survival);
        loaded
            .register_profile(2, [1; 16], "Calendar".into(), tx)
            .unwrap();
        loaded.tick();
        assert_eq!(loaded.clock().elapsed_seconds(), 1);

        let bytes = fs::read(&path).unwrap();
        let mut saved: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        for bad in [None, Some(loaded.clock())] {
            saved.clock = bad;
            let mut malformed = b"DNG3D001".to_vec();
            malformed.extend(rmp_serde::to_vec(&saved).unwrap());
            fs::write(&path, &malformed).unwrap();
            assert!(VoxelWorld::load(&path).is_err());
            assert_eq!(fs::read(&path).unwrap(), malformed);
        }
    }

    #[test]
    fn v14_is_validated_and_backed_up_before_regional_upgrade() {
        let dir = directory();
        let path = dir.path().join("world.bin");
        let w = VoxelWorld::fixture(87);
        w.save_v14_fixture(&path).unwrap();
        let bytes = fs::read(&path).unwrap();
        let old: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        let old_id = old.chunk_archive.unwrap();
        let ip = archive_path(&path, "industry", &old_id);
        let facts = fs::read(&ip).unwrap();
        fs::write(&ip, b"broken").unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert!(!path.with_extension("v14.bak").exists());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::write(&ip, facts).unwrap();

        let migrated = VoxelWorld::load(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read(path.with_extension("v14.bak")).unwrap(), bytes);
        migrated.save(&path).unwrap();
        migrated.save(&path).unwrap();
        assert_ne!(generation(&path), old_id);
        for extension in LEGACY_ARCHIVES {
            let backup = dir
                .path()
                .join(format!("world.v14.bak.{extension}/{old_id}.rkyv"));
            assert_eq!(
                fs::read(backup).unwrap(),
                fs::read(archive_path(&path, extension, &old_id)).unwrap()
            );
        }
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(w.terrain, restored.terrain);
        assert_eq!(w.ground.items(), restored.ground.items());
        assert_eq!(w.containers, restored.containers);
        assert_eq!(w.industry.ledger(), restored.industry.ledger());
    }

    #[test]
    fn negative_regions_reuse_unchanged_files_even_after_reload() {
        let dir = directory();
        let path = dir.path().join("world.bin");
        let mut world = VoxelWorld::fixture(17);
        terrain::ensure_column(&mut world.terrain, 17, [-1, 0]).unwrap();
        world.save(&path).unwrap();
        let first = generation(&path);
        let west = region_path(&path, &first, [-1, 0]);
        let east = region_path(&path, &first, [0, 0]);
        let unrelated = archive_path(&path, "chunks", &uuid::Uuid::new_v4().to_string());
        fs::write(&unrelated, b"not ours").unwrap();
        let mut world = VoxelWorld::load(&path).unwrap();
        world.tick += 1;
        world.save(&path).unwrap();
        let second = generation(&path);
        assert_ne!(first, second);
        assert_eq!(west, region_path(&path, &second, [-1, 0]));
        assert_eq!(east, region_path(&path, &second, [0, 0]));
        for extension in LEGACY_ARCHIVES.into_iter().chain([FRONTIER]) {
            assert!(!archive_path(&path, extension, &first).exists());
        }

        world.terrain.set([-1, 120, 0], PLANK);
        world.save(&path).unwrap();
        let third = generation(&path);
        assert!(!west.exists());
        let next_west = region_path(&path, &third, [-1, 0]);
        assert_ne!(next_west, west);
        assert_eq!(east, region_path(&path, &third, [0, 0]));
        world.ground.items_for_test_mut().clear();
        world.save(&path).unwrap();
        let fourth = generation(&path);
        assert!(!east.exists());
        assert_eq!(next_west, region_path(&path, &fourth, [-1, 0]));
        let east = region_path(&path, &fourth, [0, 0]);
        world.containers.get_mut(&[26, 7, 30]).unwrap().revision += 1;
        world.save(&path).unwrap();
        assert!(!east.exists());
        assert_eq!(fs::read(unrelated).unwrap(), b"not ours");
        assert_eq!(
            fs::read_dir(path.with_extension("chunks")).unwrap().count(),
            4
        );
        let restored = VoxelWorld::load(&path).unwrap();
        assert_eq!(restored.terrain, world.terrain);
        assert_eq!(restored.containers, world.containers);
        assert!(restored.ground.items().is_empty());
    }

    #[test]
    fn immutable_snapshot_and_stale_or_failed_write_protection() {
        let dir = directory();
        let path = dir.path().join("world.bin");
        let mut world = VoxelWorld::fixture(17);
        world.set_save_path(path.clone());
        let before = world.terrain.get([5, 120, 8]);
        let first = world.checkpoint_snapshot().unwrap().unwrap();
        world.terrain.set([5, 120, 8], PLANK);
        std::thread::spawn(|| first.write())
            .join()
            .unwrap()
            .unwrap();
        assert_eq!(
            VoxelWorld::load(&path).unwrap().terrain.get([5, 120, 8]),
            before
        );
        let delayed = world.checkpoint_snapshot().unwrap().unwrap();
        world.ground.items_for_test_mut().clear();
        world.save(&path).unwrap();
        let bytes = fs::read(&path).unwrap();
        /* Exercise equality under the real commit lock.
         * Origin Rust: assert!(delayed.write().is_err());
         */

        assert_eq!(delayed.write().unwrap_err().to_string(), "stale checkpoint");
        let mut duplicate = world.checkpoint_snapshot().unwrap().unwrap();
        duplicate.sequence = world
            .checkpoints
            .committed
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .sequence;
        assert_eq!(
            duplicate.write().unwrap_err().to_string(),
            "stale checkpoint"
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(VoxelWorld::load(&path).unwrap().ground.items().is_empty());

        let region = region_path(&path, &generation(&path), [0, 0]);
        fs::write(&region, b"broken").unwrap();
        assert!(VoxelWorld::load(&path).is_err());
        assert!(world.save(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read(region).unwrap(), b"broken");
        assert!(!path.with_extension("tmp").exists());
    }
}
