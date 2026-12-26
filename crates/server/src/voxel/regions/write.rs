//! One checkpoint under the session writer lock. Only a successful manifest
//! rename transfers ownership of the new files to the published generation.
use super::*;
use crate::{
    archive_io,
    chunk_data::ChunkArchive,
    entity_data::{self, EntityArchive},
    industry_data::{self, IndustryArchive},
    player_data,
};
use std::io::Write;

impl Checkpoint {
    pub(super) fn publish(
        self,
        previous: Option<&Committed>,
        mut instances: crate::items::InstanceCheck,
        generation: uuid::Uuid,
    ) -> Result<(Committed, Vec<Replacement>)> {
        let generation = generation.to_string();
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
        let partitions = partition(self.terrain, self.containers, self.items)?;
        let mut pending = PendingCheckpoint::begin(&self.path, expected)?;
        let (regions, cooling) = pending.write_regions(partitions, previous)?;
        pending.write_archives(
            &regions,
            &self.players,
            &entities,
            &industry,
            &self.frontier,
        )?;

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
        let manifest = pending.commit(&saved)?;
        let committed = Committed {
            path: self.path,
            generation,
            manifest,
            seed: self.seed,
            regions,
            sequence: self.sequence,
        };
        Ok((committed, cooling))
    }
}

fn partition(
    terrain: Grid,
    containers: BTreeMap<[i32; 3], ContainerSnapshot>,
    items: Vec<GroundItem3d>,
) -> Result<BTreeMap<Region, RegionData>> {
    let mut partitions = BTreeMap::new();
    for (origin, blocks) in terrain.blocks {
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
    for (pos, container) in containers {
        anyhow::ensure!(pos == container.position, "container key mismatch");
        let key = region([pos[0].div_euclid(16), pos[2].div_euclid(16)]);
        partitions
            .get_mut(&key)
            .context("container outside world")?
            .containers
            .insert(pos, container);
    }
    let mut ids = BTreeSet::new();
    anyhow::ensure!(items.len() <= 100_000, "too many world items");
    for item in items {
        anyhow::ensure!(ids.insert(item.id), "duplicate ground item");
        partitions
            .get_mut(&region(column_at(item.position)))
            .context("item outside world")?
            .items
            .push(item);
    }

    Ok(partitions)
}

/// Each exclusive creator owns cleanup on failure and hands off its file on
/// success. Never infer ownership from a filename or a directory listing.
#[derive(Default)]
struct Rollback {
    created: Vec<PathBuf>,
}

impl Rollback {
    fn create_new<T>(
        &mut self,
        path: PathBuf,
        create: impl FnOnce(&Path) -> Result<T>,
    ) -> Result<T> {
        let result = create(&path)?;
        self.created.push(path);
        Ok(result)
    }
}

impl Drop for Rollback {
    fn drop(&mut self) {
        for path in &self.created {
            retire(path);
        }
    }
}

struct PendingCheckpoint<'a> {
    path: &'a Path,
    expected: fd::Checkpoint<'a>,
    temp: PathBuf,
    // Fields drop in declaration order. Close the manifest before rollback on Windows.
    manifest: fs::File,
    rollback: Rollback,
}

impl<'a> PendingCheckpoint<'a> {
    fn begin(path: &'a Path, expected: fd::Checkpoint<'a>) -> Result<Self> {
        for extension in CHECKPOINT_ARCHIVES {
            fs::create_dir_all(path.with_extension(extension))?;
        }
        let temp = path.with_extension("tmp");
        let mut rollback = Rollback::default();
        let manifest = rollback.create_new(temp.clone(), |dest| {
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dest)
                .context("create checkpoint temporary manifest")
        })?;
        Ok(Self {
            path,
            expected,
            temp,
            manifest,
            rollback,
        })
    }

    fn write_regions(
        &mut self,
        partitions: BTreeMap<Region, RegionData>,
        previous: Option<&Committed>,
    ) -> Result<(BTreeMap<Region, CachedRegion>, Vec<Replacement>)> {
        let mut regions = BTreeMap::new();
        let mut cooling = Vec::new();
        for (key, mut data) in partitions {
            data.items.sort_by_key(|i| i.id);
            let old = previous.and_then(|c| c.regions.get(&key));
            let reference = if let Some(cached) = old.filter(|c| data.unchanged(&c.data)) {
                cached.verify(self.path)?;
                cached.reference.clone()
            } else {
                let reference = Reference {
                    key,
                    generation: self.expected.generation.to_owned(),
                    tick: self.expected.world_tick,
                };
                let archive = ChunkArchive::capture(
                    &data.terrain,
                    &data.containers,
                    &data.items,
                    self.expected.seed,
                    self.expected.generation.to_owned(),
                    self.expected.world_tick,
                )?;
                self.rollback
                    .create_new(reference.path(self.path), |dest| {
                        chunk_data::write_new(dest, &archive)
                    })?;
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
            regions.insert(key, CachedRegion::new(self.path, reference, data)?);
        }
        Ok((regions, cooling))
    }

    fn write_archives(
        &mut self,
        regions: &BTreeMap<Region, CachedRegion>,
        players: &PlayerArchive,
        entities: &EntityArchive,
        industry: &IndustryArchive,
        frontier: &fd::Data,
    ) -> Result<()> {
        let expected = self.expected;
        let index = Index {
            seed: expected.seed,
            generation: expected.generation.to_owned(),
            tick: expected.world_tick,
            regions: regions.values().map(|r| r.reference.clone()).collect(),
        };
        let bytes = rkyv::to_bytes::<Error>(&index).context("serialize region index")?;
        let dest = |extension| archive_path(self.path, extension, expected.generation);
        self.rollback.create_new(dest("chunks"), |path| {
            archive_io::write_new(path, INDEX_MAGIC, &bytes)
        })?;
        self.rollback.create_new(dest("players"), |path| {
            player_data::write_new(path, players)
        })?;
        self.rollback.create_new(dest("entities"), |path| {
            entity_data::write_new(path, entities)
        })?;
        self.rollback.create_new(dest("industry"), |path| {
            industry_data::write_new(path, industry)
        })?;
        fs::create_dir_all(self.path.with_extension(FRONTIER))
            .context("create frontier directory")?;
        self.rollback.create_new(dest(FRONTIER), |path| {
            fd::write_new(path, expected, frontier)
        })
    }

    fn commit(mut self, saved: &Save) -> Result<Vec<u8>> {
        let mut manifest = b"DNG3D001".to_vec();
        manifest.extend(rmp_serde::to_vec(saved)?);
        self.manifest.write_all(&manifest)?;
        self.manifest.sync_all()?;
        drop(self.manifest);
        fs::rename(&self.temp, self.path).context("replace 3D save")?;
        self.rollback.created.clear();
        Ok(manifest)
    }
}

#[cfg(test)]
mod tests;
