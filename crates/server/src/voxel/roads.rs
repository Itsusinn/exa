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
    planner: Arc<TownPlanner>,
    started: Starts,
    protected: Frozen,
    catalog: &'static structures::Catalog,
}

impl Landscape {
    // Find a small, entirely dry junction near the spawn search centre.
    // Both the landing and each candidate exit obey the earthwork limit.
    fn guide(&self) -> Option<RoadSite> {
        let mut choices = Vec::new();
        for x in 4..60 {
            for z in 4..60 {
                choices.push(((x - 28) * (x - 28) + (z - 32) * (z - 32), [x, z]));
            }
        }
        choices.sort_unstable();
        for (_, center @ [x, z]) in choices {
            let Some(RoadSurface::Land(y)) = self.surface(center) else {
                continue;
            };
            let dry = |a, b| matches!(self.surface([a,b]),Some(RoadSurface::Land(h)) if h.abs_diff(y)<=EARTHWORK);
            if !(-1..=1).all(|a| (-1..=1).all(|b| dry(x + a, z + b))) {
                continue;
            }
            if self
                .catalog
                .intersects(self.seed, [center.map(|v| v - 2), center.map(|v| v + 2)])
            {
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
}

impl RoadSnapshot for Landscape {
    fn trailhead(&self) -> Option<Xz> {
        self.guide().map(|s| s.center)
    }
    fn sites(&self, r: Xz) -> Option<Vec<RoadSite>> {
        let mut sites = self.catalog.road_sites(self.seed, r);
        if r == [0, 0] {
            sites.extend(self.guide())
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
                [-s.radius, s.radius].map(|d| s.center.map(|v| (v + d).div_euclid(16)));
            if (min[0]..=max[0])
                .any(|x| (min[1]..=max[1]).any(|z| self.protected.contains(&[x, z])))
            {
                s.exits.clear();
            }
        }
        Some(sites)
    }
    fn surface(&self, p: Xz) -> Option<RoadSurface> {
        if self.protected.contains(&p.map(|v| v.div_euclid(16))) {
            return Some(RoadSurface::Blocked);
        }
        let s = ecology::surface(self.seed, p[0], p[1]);
        Some(if s.water {
            RoadSurface::Water(24)
        } else {
            RoadSurface::Land(s.height)
        })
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
        let landscape = Landscape {
            seed,
            planner,
            started,
            protected: protected.clone(),
            catalog: structures::catalog()?,
        };
        let guide = landscape
            .guide()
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
                    running
                        .lock()
                        .unwrap()
                        .remove(&c.map(|v| v.div_euclid(REGION / 16)));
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
        let r = c.map(|v| v.div_euclid(REGION / 16));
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
    let index = |[x, y, z]: [i32; 3]| (x.rem_euclid(16) + 16 * z.rem_euclid(16) + 256 * y) as usize;
    if let Some(t) = layout {
        let start = t.roads.partition_point(|p| p[0] < c[0] * 16);
        for &p in t.roads[start..]
            .iter()
            .take_while(|p| p[0] < (c[0] + 1) * 16)
        {
            if p[2].div_euclid(16) != c[1] {
                continue;
            }
            if let Some(b) = riser(p, |q| {
                t.roads
                    .binary_search_by_key(&q, |p| [p[0], p[2]])
                    .ok()
                    .map(|i| t.roads[i][1])
            }) {
                blocks[index(p) + 256] = b;
            }
        }
    }
    if let Some([x, y, z]) = roads.guide {
        if patch.roads.keys().any(|pair| pair.contains(&[x, z])) {
            for a in x - 1..=x + 1 {
                for b in z - 1..=z + 1 {
                    if [a.div_euclid(16), b.div_euclid(16)] != c {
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
    for tile in patch
        .in_column(c)
        .ok_or_else(|| anyhow!("wrong road patch"))?
    {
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
        let old = blocks[i + 256];
        for h in y + 1..WORLD_HEIGHT {
            blocks[index([x, h, z])] = AIR
        }
        let step = patch.step([x, z]);
        if road_step(old) && step.is_some_and(|b| b != old) {
            blocks[i + 256] = ROAD_LANDING
        } else if road_step(old) {
            blocks[i + 256] = old
        } else if let Some(b) = step {
            blocks[i + 256] = b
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
