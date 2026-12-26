//! Terrain selection and display ownership for live clients and replay hosts.
//! The host owns the meshes, renderer, clock and network.
//! See the crate README for the boundary between staging and publishing a resource.

mod selection;
mod sync;
mod upload;

use crate::{CHUNK_EDGE, FAR_FINE_RADIUS};
use exa_protocol::valid_column;
pub use exa_protocol::DistantTileKey as Tile;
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
