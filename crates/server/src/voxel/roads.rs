//! Roads are derived from pinned rules and two immutable migration boundaries.
//! The cache contains geometry only. Neither worker can publish exploration.
use super::{ecology, structures};
use crate::voxel::{road_network::*, road_route::*, town_layout::*};
use anyhow::{anyhow, ensure, Result};
use exa_protocol::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{mpsc, Arc, Mutex, RwLock},
};

type Xz = [i32; 2];
pub(super) type Starts = Arc<RwLock<BTreeMap<Xz, Arc<TownLayout>>>>;
type Frozen = Arc<BTreeSet<Xz>>;

// Landscape::sites looks up both reservations with the same region key.
const _: () = assert!(REGION == TOWN_REGION_EDGE);

#[derive(Serialize, Deserialize)]
pub(in crate::voxel) struct Boundary {
    pub(super) rules: u32,
    columns: Vec<Xz>,
    pub(super) digest: u64,
}
impl Boundary {
    pub(super) fn capture(seed: u64, columns: &BTreeSet<Xz>, rules: RoadRules) -> Self {
        Self {
            rules: rules as u32,
            columns: columns.iter().copied().collect(),
            digest: columns
                .iter()
                .fold(seed, |h, &[x, z]| ecology::hash(h, x, 26, z)),
        }
    }
    pub(super) fn restore(
        self,
        seed: u64,
        known: &BTreeSet<Xz>,
    ) -> Result<(BTreeSet<Xz>, RoadRules)> {
        let rules = match self.rules {
            1 => RoadRules::Legacy,
            2 => RoadRules::IndependentGuide,
            _ => anyhow::bail!("unsupported road rules {}", self.rules),
        };
        let frozen = self.columns.iter().copied().collect();
        ensure!(
            self.columns.windows(2).all(|w| w[0] < w[1])
                && self.columns.iter().all(|c| known.contains(c))
                && Self::capture(seed, &frozen, rules).digest == self.digest,
            "invalid road rules or exploration boundary"
        );
        Ok((frozen, rules))
    }
}

struct Landscape {
    seed: u64,
    guide: Option<RoadSite>,
    planner: Arc<TownPlanner>,
    started: Starts,
    protected: Frozen,
    catalog: &'static structures::Catalog,
}

fn road_surface(seed: u64, protected: &BTreeSet<Xz>, p: Xz) -> RoadSurface {
    if protected.contains(&p.map(|v| v.div_euclid(CHUNK_EDGE))) {
        return RoadSurface::Blocked;
    }
    let s = ecology::surface(seed, p[0], p[1]);
    if s.water {
        RoadSurface::Water(24)
    } else {
        RoadSurface::Land(s.height)
    }
}

// Resolve the junction once per snapshot. A rejected site also stays absent.
fn find_guide(
    seed: u64,
    protected: &BTreeSet<Xz>,
    catalog: &structures::Catalog,
) -> Option<RoadSite> {
    let sample = |p| road_surface(seed, protected, p);
    let mut choices = Vec::new();
    for x in 4..60 {
        for z in 4..60 {
            choices.push(((x - 28) * (x - 28) + (z - 32) * (z - 32), [x, z]));
        }
    }
    choices.sort_unstable();
    for (_, center @ [x, z]) in choices {
        let RoadSurface::Land(y) = sample(center) else {
            continue;
        };
        let dry =
            |a, b| matches!(sample([a, b]), RoadSurface::Land(h) if h.abs_diff(y) <= EARTHWORK);
        if !(-1..=1).all(|a| (-1..=1).all(|b| dry(x + a, z + b))) {
            continue;
        }
        if catalog.intersects(seed, [center.map(|v| v - 2), center.map(|v| v + 2)]) {
            return None;
        }
        let mut exits = Vec::new();
        for outward @ [dx, dz] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
            let (a, b) = (x + dx * 2, z + dz * 2);
            if (-1..=1).all(|i| dry(a + dz * i, b - dx * i)) {
                exits.push(Gate {
                    at: [a, y, b],
                    outward,
                });
            }
        }
        if !exits.is_empty() {
            return Some(RoadSite {
                center,
                radius: 2,
                exits,
            });
        }
    }
    None
}

impl RoadSnapshot for Landscape {
    fn trailhead(&self) -> Option<Xz> {
        self.guide.as_ref().map(|s| s.center)
    }
    fn sites(&self, r: Xz) -> Option<Vec<RoadSite>> {
        let mut sites = self.catalog.road_sites(self.seed, r);
        if r == [0, 0] {
            sites.extend(self.guide.clone());
        }
        if let Some(c) = self.planner.candidate(r) {
            let pinned = self.started.read().unwrap().get(&r).cloned();
            if let Some(t) = pinned.or_else(|| self.planner.layout(r)) {
                sites.push(RoadSite {
                    center: c.center,
                    radius: t.radius,
                    exits: t
                        .exits
                        .iter()
                        .map(|g| Gate {
                            at: g.at,
                            outward: g.outward,
                        })
                        .collect(),
                });
            }
        }
        for s in &mut sites {
            let [min, max] =
                [-s.radius, s.radius].map(|d| s.center.map(|v| (v + d).div_euclid(CHUNK_EDGE)));
            if (min[0]..=max[0])
                .any(|x| (min[1]..=max[1]).any(|z| self.protected.contains(&[x, z])))
            {
                s.exits.clear();
            }
        }
        Some(sites)
    }
    fn surface(&self, p: Xz) -> Option<RoadSurface> {
        Some(road_surface(self.seed, &self.protected, p))
    }
}

pub(super) struct Roads {
    pub(super) protected: Frozen,
    guide: Option<[i32; 3]>,
    net: Arc<RoadNetwork>,
    queue: mpsc::SyncSender<Xz>,
    pending: Arc<Mutex<BTreeSet<Xz>>>,
}

fn complete(net: &RoadNetwork, c: Xz) -> Result<Arc<RoadPatch>> {
    let mut job = net
        .column(c)
        .map_err(|e| anyhow!("road column {c:?}: {e:?}"))?;
    loop {
        match job.poll() {
            Ok(p) => return Ok(p),
            Err(NetworkError::Yield) => std::thread::yield_now(),
            Err(e) => return Err(anyhow!("road planning {c:?}: {e:?}")),
        }
    }
}

impl Roads {
    #[cfg(test)]
    pub(super) fn occupancy(&self) -> [usize; 3] {
        self.net.occupancy()
    }

    pub(super) fn rules(&self) -> RoadRules {
        self.net.rules
    }

    pub(super) fn new(
        seed: u64,
        rules: RoadRules,
        planner: Arc<TownPlanner>,
        started: Starts,
        protected: Frozen,
    ) -> Result<Self> {
        let catalog = structures::catalog()?;
        let landscape = Landscape {
            seed,
            guide: find_guide(seed, &protected, catalog),
            planner,
            started,
            protected: protected.clone(),
            catalog,
        };
        let guide = landscape
            .guide
            .as_ref()
            .and_then(|s| s.exits.first().map(|g| [s.center[0], g.at[1], s.center[1]]));
        let net = Arc::new(
            RoadNetwork::new(
                seed,
                rules,
                RoadBounds {
                    limit: WORLD_LIMIT,
                    height: WORLD_HEIGHT,
                },
                landscape,
            )
            .map_err(|e| anyhow!("road bounds: {e:?}"))?,
        );
        let (queue, rx) = mpsc::sync_channel::<Xz>(32);
        let pending = Arc::new(Mutex::new(BTreeSet::new()));
        let running = pending.clone();
        let weak = Arc::downgrade(&net);
        std::thread::Builder::new()
            .name("exa-roads".into())
            .spawn(move || {
                while let Ok(c) = rx.recv() {
                    let Some(net) = weak.upgrade() else { break };
                    if let Err(e) = complete(&net, c) {
                        tracing::error!(%e,"road generation deferred")
                    }
                    running.lock().unwrap().remove(&column_region(c));
                }
            })?;
        Ok(Self {
            net,
            protected,
            queue,
            pending,
            guide,
        })
    }

    // Only startup, distant workers and synchronous fixture generation wait.
    pub(super) fn patch(&self, c: Xz) -> Result<Arc<RoadPatch>> {
        complete(&self.net, c)
    }
    pub(super) fn request(&self, c: Xz) -> Option<Arc<RoadPatch>> {
        if let Some(hit) = self.net.cached(c) {
            return Some(hit);
        }
        let r = column_region(c);
        let mut pending = self.pending.lock().unwrap();
        if pending.insert(r) && self.queue.try_send(c).is_err() {
            pending.remove(&r);
        }
        None
    }
}

pub(super) fn paint(
    roads: &Roads,
    c: Xz,
    blocks: &mut [u8],
    layout: Option<&TownLayout>,
    patch: &RoadPatch,
) -> Result<()> {
    let tiles = patch
        .in_column(c)
        .ok_or_else(|| anyhow!("wrong road patch"))?;
    const AREA: i32 = CHUNK_EDGE * CHUNK_EDGE;
    let index = |[x, y, z]: [i32; 3]| {
        (x.rem_euclid(CHUNK_EDGE) + CHUNK_EDGE * z.rem_euclid(CHUNK_EDGE) + AREA * y) as usize
    };
    if let Some(t) = layout {
        let start = t.roads.partition_point(|p| p[0] < c[0] * CHUNK_EDGE);
        for &p in t.roads[start..]
            .iter()
            .take_while(|p| p[0] < (c[0] + 1) * CHUNK_EDGE)
        {
            if p[2].div_euclid(CHUNK_EDGE) != c[1] {
                continue;
            }
            if let Some(b) = riser(p, |q| {
                t.roads
                    .binary_search_by_key(&q, |p| [p[0], p[2]])
                    .ok()
                    .map(|i| t.roads[i][1])
            }) {
                blocks[index(p) + AREA as usize] = b;
            }
        }
    }
    if let Some([x, y, z]) = roads.guide {
        if patch.roads.keys().any(|pair| pair.contains(&[x, z])) {
            for a in x - 1..=x + 1 {
                for b in z - 1..=z + 1 {
                    if [a.div_euclid(CHUNK_EDGE), b.div_euclid(CHUNK_EDGE)] != c {
                        continue;
                    }
                    for h in y - 6..WORLD_HEIGHT {
                        blocks[index([a, h, b])] = if h < y {
                            STONE
                        } else if h == y {
                            GRAVEL
                        } else {
                            AIR
                        };
                    }
                }
            }
        }
    }
    for tile in tiles {
        let [x, y, z] = tile.pos;
        let i = index(tile.pos);
        if tile.bridge {
            // Driven timber piles at regular intervals, retaining the river.
            let down = (x + z).rem_euclid(4) == 0;
            for h in (1..y).rev() {
                let b = &mut blocks[index([x, h, z])];
                if !matches!(*b, AIR | WATER | ICE | LEAVES | PINE_LEAVES | BIRCH_LEAVES) {
                    break;
                }
                if down {
                    *b = WOOD;
                }
            }
            blocks[i] = PLANK;
        } else {
            for h in (y - 6).max(1)..y {
                blocks[index([x, h, z])] = STONE
            }
            blocks[i] = GRAVEL;
        }
        let above = i + AREA as usize;
        let old = blocks[above];
        for h in y + 1..WORLD_HEIGHT {
            blocks[index([x, h, z])] = AIR
        }
        let step = patch.step([x, z]);
        if road_step(old) && step.is_some_and(|b| b != old) {
            blocks[above] = ROAD_LANDING
        } else if road_step(old) {
            blocks[above] = old
        } else if let Some(b) = step {
            blocks[above] = b
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "road_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "vehicle_roads.rs"]
mod vehicle_roads;
