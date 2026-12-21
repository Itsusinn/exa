//! Display ownership for replay hosts. No mesh, renderer, clock or network is owned here.
//! See the crate README for the boundary between staging and publishing a resource.

mod selection;
mod upload;

use crate::{distant_plan, CHUNK_EDGE, FAR_FINE_RADIUS, VIEW_RADIUS};
pub use exa_protocol::DistantTileKey as Tile;
use exa_protocol::{
    distant_tile_block_count, valid_column, valid_voxel, MAX_CACHED_TILES, MAX_DISTANT_CACHE_BYTES,
    MAX_LOADED_SECTIONS,
};
pub use selection::{Cut, Report, Work};
use std::collections::{BTreeMap, BTreeSet};
pub use upload::{StageError, Uploads};

pub type Section = [i32; 3];

// Display budgets. The similarly sized protocol cache holds raw blocks independently.
pub const MAX_NODES: usize = 1536;
pub const MAX_FINE_VERTICES: usize = 24_576;
pub const MAX_COARSE_VERTICES: usize = 4096;
pub const MAX_VERTICES: usize = MAX_NODES * MAX_FINE_VERTICES;
pub const MAX_FALLBACK: usize = 96;
pub const MAX_FALLBACK_VERTICES: usize = 300_000;
pub const FALLBACK_MS: u64 = 3000;

/// Session generation and **network** epoch, independent of Playback's local epoch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Network {
    pub session: u64,
    pub epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub revision: u64,
    pub mesh_revision: u64,
}

/// One ordered model snapshot after applying all events of a step.
/// Only dirty sections still present in the grid need new near tickets.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub network: Network,
    pub center: [i32; 2],
    pub world_ready: bool,
    pub raw: BTreeMap<Tile, Version>,
    pub sections: BTreeSet<Section>,
    pub dirty: BTreeSet<Section>,
}

/// Stable handle for host storage. Keep the original ticket while reusing a resident
/// across view changes. Never stamp a late callback with a newer ticket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ticket {
    Near {
        network: Network,
        origin: Section,
        serial: u64,
    },
    Far {
        network: Network,
        tile: Tile,
        version: Version,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resident {
    pub ticket: Ticket,
    pub vertices: usize,
    /// Last selection change, or time of transfer into the fallback pool.
    pub since_ms: u64,
}

/// Apply releases after switching to the new cut. Cancelled tickets never
/// entered display ownership. Unaccepted completions remain caller-owned.
#[derive(Default, Debug)]
#[must_use]
pub struct Changes {
    pub installed: Vec<Ticket>,
    /// Removed from near residency, possibly still visible in the fallback pool.
    pub unloaded: BTreeSet<Ticket>,
    pub released: BTreeSet<Ticket>,
    pub cancelled: BTreeSet<Ticket>,
    /// Reuse staged CPU geometry under a new ticket, never an old upload callback.
    pub retagged: BTreeMap<Ticket, Ticket>,
}

#[derive(Default)]
pub struct Display {
    network: Network,
    center: [i32; 2],
    world_ready: bool,
    now: u64,
    serial: u64,
    roots: BTreeSet<Tile>,
    wanted: BTreeSet<Tile>,
    leaves: BTreeSet<Tile>,
    raw: BTreeMap<Tile, Version>,
    known: BTreeMap<Tile, Version>,
    targets: BTreeMap<Section, Ticket>,
    ready: BTreeMap<Ticket, usize>,
    near: BTreeMap<Section, Resident>,
    far: BTreeMap<Tile, Resident>,
    vertices: usize,
    fallback: Vec<Resident>,
    expired: usize,
    cut: Cut,
}

fn fine([x, _, z]: Section) -> Tile {
    Tile {
        origin: [x, z],
        stride: 1,
    }
}

fn in_radius(key: Tile, center: [i32; 2], radius: i32) -> bool {
    (0..2).all(|i| {
        key.origin[i] < (center[i] + radius + 1) * CHUNK_EDGE
            && key.origin[i] + key.span() > (center[i] - radius) * CHUNK_EDGE
    })
}

fn ancestor(key: Tile, stride: u8) -> Tile {
    let size = CHUNK_EDGE * i32::from(stride);
    Tile {
        origin: key.origin.map(|v| v.div_euclid(size) * size),
        stride,
    }
}

impl Display {
    pub fn roots(&self) -> &BTreeSet<Tile> {
        &self.roots
    }
    pub fn wanted(&self) -> &BTreeSet<Tile> {
        &self.wanted
    }
    pub fn leaves(&self) -> &BTreeSet<Tile> {
        &self.leaves
    }
    pub fn raw(&self) -> &BTreeMap<Tile, Version> {
        &self.raw
    }
    pub fn watermarks(&self) -> &BTreeMap<Tile, Version> {
        &self.known
    }
    pub fn near_targets(&self) -> &BTreeMap<Section, Ticket> {
        &self.targets
    }
    /// Deduplicate any in-flight near jobs by the returned ticket.
    pub fn pending_near(&self) -> impl Iterator<Item = (Section, Ticket)> + '_ {
        self.targets.iter().filter_map(|(&s, &t)| {
            (!self.ready.contains_key(&t) && self.near.get(&s).is_none_or(|r| r.ticket != t))
                .then_some((s, t))
        })
    }
    pub fn ready(&self) -> &BTreeMap<Ticket, usize> {
        &self.ready
    }
    pub fn near(&self) -> &BTreeMap<Section, Resident> {
        &self.near
    }
    pub fn far(&self) -> &BTreeMap<Tile, Resident> {
        &self.far
    }
    pub fn cut(&self) -> &Cut {
        &self.cut
    }

    /// Deterministic draw list: near by origin, fallback by admission order,
    /// far by tile. Empty entries preserve ownership but need no draw call.
    pub fn visible(&self) -> impl Iterator<Item = &Resident> {
        self.cut
            .near
            .iter()
            .map(|s| &self.near[s])
            .chain(&self.fallback)
            .chain(self.cut.far.iter().map(|k| &self.far[k]))
    }

    /// Applies a complete roster, including silent removals of empty sections.
    /// All validation precedes mutation. A new session resets every watermark.
    pub fn sync(&mut self, input: Snapshot, now_ms: u64) -> Result<Changes, &'static str> {
        let Snapshot {
            network,
            center,
            world_ready,
            raw,
            sections,
            dirty,
        } = input;
        if network.session == 0
            || network.epoch == 0
            || network < self.network
            || (network == self.network && self.roots.is_empty())
            || (network == self.network && center != self.center)
            || !valid_column(center)
        {
            return Err("invalid or stale network view");
        }
        if sections.len() > MAX_LOADED_SECTIONS
            || sections
                .iter()
                .any(|&s| !valid_voxel(s) || s.iter().any(|v| v % CHUNK_EDGE != 0))
        {
            return Err("invalid near grid");
        }
        if raw.len() > MAX_CACHED_TILES
            || raw
                .keys()
                .copied()
                .map(distant_tile_block_count)
                .sum::<Option<usize>>()
                .is_none_or(|bytes| bytes > MAX_DISTANT_CACHE_BYTES)
        {
            return Err("invalid raw cache");
        }

        let mut changes = if network.session != self.network.session {
            self.close()
        } else {
            Changes::default()
        };
        self.now = self.now.max(now_ms);
        let replan = network != self.network;
        let mut changed = BTreeSet::new();
        if replan {
            let plan = distant_plan(center);
            self.roots = plan.roots.into_iter().collect();
            self.leaves = plan.leaves;
            self.wanted = plan.nodes.into_iter().collect();
            self.network = network;
            self.center = center;
            self.far.retain(|&tile, old| {
                if self.roots.contains(&ancestor(tile, 32)) {
                    return true;
                }
                changes.released.insert(old.ticket);
                self.vertices -= old.vertices;
                false
            });
        }
        self.world_ready = world_ready;
        self.raw = raw;
        for (&tile, &version) in &self.raw {
            let stamp = self.known.entry(tile).or_insert(version);
            if version.mesh_revision > stamp.mesh_revision {
                *stamp = version;
                if self.far.contains_key(&tile) {
                    changed.insert(ancestor(tile, 32));
                }
            }
        }
        self.prune_watermarks();
        self.targets
            .retain(|&s, _| sections.contains(&s) && in_radius(fine(s), center, VIEW_RADIUS));
        for origin in sections {
            if !in_radius(fine(origin), center, VIEW_RADIUS) {
                continue;
            }
            let old = self.targets.get(&origin);
            let installed = self.near.get(&origin).map(|r| &r.ticket);
            if dirty.contains(&origin)
                || old.is_none()
                || (old != installed
                    && !matches!(old, Some(Ticket::Near { network: n, .. }) if *n == network))
            {
                if installed.is_some() {
                    changed.insert(ancestor(fine(origin), 32));
                }
                self.serial += 1;
                self.targets.insert(
                    origin,
                    Ticket::Near {
                        network,
                        origin,
                        serial: self.serial,
                    },
                );
            }
        }
        self.reconcile_ready(&mut changes);

        // Select against the new watermarks before deciding which old terrain
        // still needs temporary coverage. Retire replaced slots before admission.
        let mut removed = Vec::new();
        self.near.retain(|&s, r| {
            if self.targets.contains_key(&s) {
                return true;
            }
            changed.insert(ancestor(fine(s), 32));
            removed.push((s, *r));
            false
        });
        self.select(&mut changes, (!replan).then_some(&changed));
        let mut vertices = self.fallback_vertices();
        for (origin, mut old) in removed {
            changes.unloaded.insert(old.ticket);
            if old.vertices > 0
                && in_radius(fine(origin), center, FAR_FINE_RADIUS)
                && !self.cut.far.contains(&fine(origin))
                && self.fallback.len() < MAX_FALLBACK
                && old.vertices <= MAX_FALLBACK_VERTICES - vertices
            {
                old.since_ms = self.now;
                vertices += old.vertices;
                self.fallback.push(old);
            } else {
                changes.released.insert(old.ticket);
            }
        }
        Ok(changes)
    }

    fn prune_watermarks(&mut self) {
        self.known
            .retain(|tile, _| self.raw.contains_key(tile) || self.far.contains_key(tile));
    }

    // Scene::take_distant already removed the CPU dirty flag. If a retained
    // tile still matches BOTH revisions, don't lose that work on an epoch
    // change. A previous-session queue was dropped by close() above.
    fn reconcile_ready(&mut self, changes: &mut Changes) {
        for ticket in self.ready.keys().copied().collect::<Vec<_>>() {
            if self.current(ticket) {
                continue;
            }
            let count = self.ready.remove(&ticket).unwrap();
            if let Ticket::Far { tile, version, .. } = ticket {
                let new = Ticket::Far {
                    network: self.network,
                    tile,
                    version,
                };
                if self.current(new) {
                    self.ready.insert(new, count);
                    changes.retagged.insert(ticket, new);
                    continue;
                }
            }
            changes.cancelled.insert(ticket);
        }
    }

    /// Oldest outstanding first. Pass these origins to Mesher::set_fallback_columns.
    pub fn fallback_priority(&self) -> Vec<[i32; 2]> {
        let mut seen = BTreeSet::new();
        self.fallback
            .iter()
            .filter_map(|r| {
                let Ticket::Near { origin, .. } = r.ticket else {
                    unreachable!()
                };
                let key = fine(origin).origin;
                seen.insert(key).then_some(key)
            })
            .collect()
    }

    pub fn fallback(&self) -> &[Resident] {
        &self.fallback
    }
    fn fallback_vertices(&self) -> usize {
        self.fallback.iter().map(|r| r.vertices).sum()
    }

    /// Disconnect. Require a strictly higher session on reuse.
    pub fn close(&mut self) -> Changes {
        let changes = Changes {
            unloaded: self.near.values().map(|r| r.ticket).collect(),
            released: self
                .near
                .values()
                .chain(self.far.values())
                .chain(&self.fallback)
                .map(|r| r.ticket)
                .collect(),
            cancelled: self.ready.keys().copied().collect(),
            ..Changes::default()
        };
        let session = self.network.session;
        *self = Self::default();
        self.network = Network {
            session,
            epoch: u64::MAX,
        };
        changes
    }
}
