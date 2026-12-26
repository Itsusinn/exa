//! An immutable current region index and v3 chunk archives. The manifest rename is
//! the only commit point. The writer cache is never locked by the tick loop.
mod dismount;
mod sequence;
mod write;
use super::*;
use crate::{
    archive_io::MappedArchive,
    chunk_data::{self, RestoredChunks},
    entity_data::EntityData,
    frontier_data as fd,
    industry_data::ExchangeLedger,
    player_data::PlayerArchive,
};
use exa_simulation::grid::PalettedSection;
use rkyv::rancor::Error;
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, Weak,
    },
};

pub(super) const WORLD_VERSION: u32 = 29;
const INDEX_MAGIC: &[u8; 8] = b"DNGREG01";
const CHUNKS: &str = "chunks";
pub(super) const PLAYERS: &str = "players";
pub(super) const ENTITIES: &str = "entities";
pub(super) const INDUSTRY: &str = "industry";
const FRONTIER: &str = "frontier";
const CHECKPOINT_ARCHIVES: [&str; 4] = [CHUNKS, PLAYERS, ENTITIES, INDUSTRY];

pub(super) fn archive_directories() -> impl Iterator<Item = &'static str> {
    CHECKPOINT_ARCHIVES.into_iter().chain([FRONTIER])
}

type Region = [i32; 2];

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
        path.with_extension(CHUNKS)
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

pub(super) fn archive_path(path: &Path, extension: &str, generation: &str) -> PathBuf {
    path.with_extension(extension)
        .join(format!("{generation}.rkyv"))
}

fn read_index(path: &Path, generation: &str) -> Result<Index> {
    let file = MappedArchive::open(&archive_path(path, CHUNKS, generation), INDEX_MAGIC)?;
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
    original: Weak<PalettedSection>,
    packed: Arc<PalettedSection>,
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
        let (archive, mut part) = chunk_data::read_restored(&reference.path(path))?;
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
        drop(archive);
        // Release each validated region's 4 KiB arrays before reading the next.
        // Both the world and the checkpoint cache share these immutable copies.
        for (&origin, section) in &mut part.terrain.blocks {
            if let Some(packed) = section.compact() {
                *section = Arc::new(packed);
            }
            decoded.terrain.blocks.insert(origin, Arc::clone(section));
        }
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

fn retire(path: &Path) {
    if let Err(error) = fs::remove_file(path) {
        tracing::warn!(?path, %error, "could not retire unused checkpoint file");
    }
}

impl Committed {
    fn retire_obsolete(&self, current: &Self) {
        for extension in archive_directories() {
            retire(&archive_path(&self.path, extension, &self.generation));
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
        persistence::validate_player_items(&self.players.players, &mut instances)?;
        for item in self.containers.values().flat_map(|c| &c.items) {
            persistence::validate_saved_id(&item.item_id)?;
            instances.check(&item.item_id, item.quantity, item.instance)?;
        }
        for item in &self.guest_items {
            instances.check(&item.item_id, item.quantity, item.instance)?;
        }
        for item in &self.items {
            persistence::validate_saved_id(&item.item_id)?;
            instances.check(&item.item_id, 1, item.instance)?;
        }
        if let Some(survival) = &self.survival {
            survival.validate(self.players.players.iter(), self.clock, &mut instances)?;
        }
        Ok(instances)
    }

    pub fn write(self) -> Result<()> {
        let instances = self.external_instances()?;
        let path = &self.path;
        let checkpoints = self.checkpoints.clone();
        let mut writer = checkpoints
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
        let (committed, cooling) = self.publish(previous, instances, uuid::Uuid::new_v4())?;
        if let Some(old) = previous {
            old.retire_obsolete(&committed);
        }
        *writer = Some(committed);
        // Publish only after the rename. Superseded work is discarded here on
        // the worker thread, never as an unbounded step of the simulation.
        if let Ok(mut next) = checkpoints.cooling.lock() {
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
        crate::test_dir("region-tests")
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
        let saved = Arc::clone(&loaded.terrain.blocks[&edited]);
        loaded.terrain.set(edited, AIR);
        assert_eq!(compact_count(&loaded), total);
        assert_eq!(saved[0], PLANK);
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
        for extension in archive_directories() {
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
        let published = generation(&path);
        let mut invalid = world.checkpoint_snapshot().unwrap().unwrap();
        invalid.items[0].item_id = "exa:missing/item".into();
        assert_eq!(
            invalid.write().unwrap_err().to_string(),
            "invalid saved item ID"
        );
        assert_eq!(generation(&path), published);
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
