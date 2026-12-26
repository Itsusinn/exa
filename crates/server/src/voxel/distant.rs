//! Exact, progressive display-only terrain. Preview data never enters Grid/save.
use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
mod batch;
mod cache;
mod dispatch;
#[path = "distant_source.rs"]
mod source;
#[path = "distant_tile.rs"]
mod tile;
use cache::{Cache, Payload};
use source::Summary;
use tile::Assembly;

pub(crate) const BATCH_COLUMNS: usize = 4;
/// At most two 32KiB fine tiles can wait behind the active network frame.
pub(crate) const FAR_QUEUE_CAPACITY: usize = 2;
const SOURCE_ENTRIES: usize = 131072;
const SOURCE_BYTES: usize = 32 * 1024 * 1024;
const TILE_ENTRIES: usize = 2048;
const TILE_BYTES: usize = 32 * 1024 * 1024;
pub(crate) const CACHE_PATCHES: usize = 32;
const SEND_BYTES: usize = 64 * 1024;
type Key = DistantTileKey;

#[derive(Default)]
pub(super) struct Subscription {
    queued: Option<View>,
}

// A baseline exists only once the connection has accepted its DistantView.
struct View {
    center: [i32; 2],
    epoch: u64,
    nodes: Vec<Key>,
    sent: BTreeMap<Key, u64>,
}

struct CachedSource {
    revision: u64,
    known: bool,
    summary: Arc<Summary>,
}

impl Payload for CachedSource {
    fn bytes(&self) -> usize {
        self.summary.bytes()
    }
}

struct CachedTile {
    revision: u64,
    assembly: Assembly,
}

impl Payload for CachedTile {
    fn bytes(&self) -> usize {
        self.assembly.bytes()
    }
}

#[derive(Default)]
pub(super) struct State {
    #[cfg(test)]
    pub(super) costs: Option<Costs>,
    sources: Cache<[i32; 2], CachedSource, SOURCE_ENTRIES, SOURCE_BYTES>,
    tiles: Cache<Key, CachedTile, TILE_ENTRIES, TILE_BYTES>,
    revisions: BTreeMap<[i32; 2], u64>,
    tile_revisions: BTreeMap<Key, u64>,
    revision: u64,
    turn: usize,
    views: Vec<(u32, [i32; 2])>,
    wanted: BTreeSet<Key>,
}

fn key_for(column: [i32; 2], stride: u8) -> Key {
    let span = 16 * i32::from(stride);
    Key {
        origin: column.map(|v| (v * 16).div_euclid(span) * span),
        stride,
    }
}

impl State {
    fn source_revision(&self, c: [i32; 2]) -> u64 {
        self.revisions.get(&c).copied().unwrap_or(0)
    }
    fn tile_revision(&self, k: Key) -> u64 {
        self.tile_revisions.get(&k).copied().unwrap_or(0)
    }
    fn minimum(&self, c: [i32; 2]) -> Option<u8> {
        [1, 2, 4, 8, 16, 32]
            .into_iter()
            .find(|&s| self.wanted.contains(&key_for(c, s)))
            .map(|s| s.min(16))
    }

    pub(super) fn invalidate(&mut self, c: [i32; 2]) {
        self.revision = self
            .revision
            .checked_add(1)
            .expect("terrain revision exhausted");
        self.revisions.insert(c, self.revision);
        self.sources.remove(c);
        for stride in [1, 2, 4, 8, 16, 32] {
            let key = key_for(c, stride);
            self.tile_revisions.insert(key, self.revision);
            self.tiles.update(key, |tile| {
                tile.assembly.clear(c);
                tile.revision = self.revision;
            });
        }
    }

    fn ensure_tile(&mut self, key: Key) {
        if self.tiles.peek(key).is_some() {
            return;
        }
        self.tiles.insert(
            key,
            CachedTile {
                revision: self.tile_revision(key),
                assembly: Assembly::new(key),
            },
        );
    }
    fn feed(&mut self, c: [i32; 2], summary: &Summary) {
        // One fully read/generated source contributes to every requested level.
        for stride in [1, 2, 4, 8, 16, 32] {
            let key = key_for(c, stride);
            if !self.wanted.contains(&key) || summary.get(stride.min(16)).is_none() {
                continue;
            }
            self.ensure_tile(key);
            // Completing a root can grow it and trigger eviction during update.
            self.tiles.touch(key);
            self.tiles.update(key, |tile| {
                tile.assembly.add(c, summary);
            });
        }
    }
    fn cache_source(&mut self, output: Output) {
        let c = output.column;
        let summary = Arc::new(output.summary);
        self.sources.insert(
            c,
            CachedSource {
                revision: output.revision,
                known: output.known,
                summary: Arc::clone(&summary),
            },
        );
        self.feed(c, &summary);
    }
}

pub(crate) struct Input {
    #[cfg(test)]
    pub(crate) queued: Option<std::time::Instant>,
    pub(crate) column: [i32; 2],
    minimum: u8,
    revision: u64,
    seed: u64,
    towns: Arc<terrain::towns::Towns>,
    blocks: Option<Vec<u8>>,
}
pub(crate) struct Output {
    #[cfg(test)]
    pub(crate) sample: Option<Sample>,
    column: [i32; 2],
    revision: u64,
    known: bool,
    summary: Summary,
}

#[cfg(test)]
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Costs {
    pub(crate) copies: usize,
    pub(crate) copy_ns: u64,
    pub(crate) commits: usize,
    pub(crate) commit_ns: u64,
}

#[cfg(test)]
pub(crate) struct Sample {
    pub(crate) queued: std::time::Instant,
    pub(crate) start: std::time::Instant,
    pub(crate) reduced: std::time::Instant,
    pub(crate) end: std::time::Instant,
    pub(crate) known: bool,
    pub(crate) column: [i32; 2],
}

#[cfg(test)]
impl VoxelWorld {
    pub(crate) fn take_costs(&mut self) -> Costs {
        self.distant
            .costs
            .replace(Costs::default())
            .unwrap_or_default()
    }

    pub(crate) fn current_revision(&self, key: Key) -> u64 {
        self.distant.tile_revision(key)
    }
}

pub(crate) fn build_batch(inputs: Vec<Input>, cancelled: &AtomicBool) -> Vec<Output> {
    inputs
        .into_iter()
        .take(BATCH_COLUMNS)
        .map_while(|input| {
            if cancelled.load(Ordering::Relaxed) {
                return None;
            }
            let known = input.blocks.is_some();
            #[cfg(test)]
            let start = input
                .queued
                .map(|queued| (queued, std::time::Instant::now()));
            let blocks = match input.blocks {
                Some(blocks) => Ok(blocks),
                None => terrain::preview(input.seed, input.column, &input.towns),
            };
            #[cfg(test)]
            let times = start.map(|(q, s)| (q, s, std::time::Instant::now()));
            Some(blocks.map(|blocks| Output {
                column: input.column,
                revision: input.revision,
                known,
                summary: Summary::from_column(blocks, input.minimum),
                #[cfg(test)]
                sample: times.map(|(queued, start, reduced)| Sample {
                    queued,
                    start,
                    reduced,
                    end: std::time::Instant::now(),
                    known,
                    column: input.column,
                }),
            }))
        })
        .filter_map(|result| match result {
            Ok(output) => Some(output),
            Err(error) => {
                tracing::error!(%error,"distant preview failed; facts unchanged");
                None
            }
        })
        .collect()
}

impl VoxelWorld {
    pub(crate) fn attach_distant_sender(
        &mut self,
        id: u32,
        tx: mpsc::Sender<ServerMessage>,
    ) -> Result<()> {
        let player = self.players.get_mut(&id).context("unknown player")?;
        anyhow::ensure!(
            player.connection.distant_tx.is_none(),
            "distant sender already attached"
        );
        player.connection.distant_tx = Some(tx);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn distant_occupancy(&self) -> [usize; 4] {
        let [sources, source_bytes] = self.distant.sources.occupancy();
        let [tiles, tile_bytes] = self.distant.tiles.occupancy();
        [sources, source_bytes, tiles, tile_bytes]
    }

    #[cfg(test)]
    pub(crate) fn cold_preview_count(&self) -> usize {
        self.distant
            .sources
            .values()
            .filter(|source| !source.known)
            .count()
    }

    #[cfg(test)]
    fn distant_input(&mut self) -> Vec<Input> {
        let mut patches = CACHE_PATCHES;
        self.distant_batch(BTreeSet::new(), &mut patches)
    }

    pub(crate) fn apply_distant(&mut self, outputs: Vec<Output>) {
        for output in outputs.into_iter().take(BATCH_COLUMNS) {
            if output.revision != self.distant.source_revision(output.column)
                || output.known != self.terrain.has_column(output.column)
                || self.distant.minimum(output.column).is_none()
            {
                continue;
            }
            self.distant.cache_source(output);
        }
    }
}

#[cfg(test)]
mod tests;
