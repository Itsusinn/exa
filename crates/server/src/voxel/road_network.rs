//! Deterministic local roads. One RoadNetwork per immutable generation snapshot.
//! Poll a job off the simulation thread. Only Ok is a complete decision: never
//! paint or persist a missing road on Yield, Unavailable or invalid input.
use super::road_route::{
    plan_road, RoadBounds, RoadRoute, RoadSurface, RoadTile, EARTHWORK, MAX_DETOUR, MAX_DISTANCE,
};
use exa_model::{CHUNK_EDGE, WORLD_LIMIT};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

mod job;
#[cfg(test)]
mod tests;

use job::Query;
pub(crate) use job::RoadJob;

type Xz = [i32; 2];
type Pair = [Xz; 2];
pub(crate) const REGION: i32 = 192;
const REACH: i32 = 2 * REGION;
const RADIUS: i32 = 80;
const MARGIN: i32 = MAX_DETOUR as i32 / 2 + 1; // out and back, plus shoulder
const SITES: usize = 6;
const GATES: usize = 8;
const NEIGHBORS: usize = 2;
const TRIES: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct Gate {
    pub at: [i32; 3],
    pub outward: Xz,
}

/// Town, village, castle or guide point. The center is its unique stable key.
/// The square is reserved even for a protected site with no usable exits.
/// A single guided exit can use a radius-one reservation.
#[derive(Clone, Debug)]
pub(crate) struct RoadSite {
    pub center: Xz,
    pub radius: i32,
    pub exits: Vec<Gate>,
}

/// Return the *complete* set with centers in this 192-block region. Use D's
/// actual saved/planned exits, never a prediction of whether a town exists.
/// None means transient, Some(empty) means definitely empty. Surface must use
/// indexed world data and frozen exclusions, including saved roads/buildings.
/// Supply Land at authorized gate strips only if not independently protected.
/// Return Blocked for frozen exploration, player edits and reservations that
/// cannot be opened. Never use live exploration order as part of this input.
/// Network applies the supplied site reservations itself.
pub(crate) trait RoadSnapshot: Send + Sync {
    fn sites(&self, region: Xz) -> Option<Vec<RoadSite>>;
    fn surface(&self, p: Xz) -> Option<RoadSurface>;
    fn trailhead(&self) -> Option<Xz> {
        None
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum NetworkError {
    /// Retain the job and resume later. Never persist an empty road decision.
    Yield,
    /// Retry when snapshot data is available. No negative entry was published.
    Unavailable,
    /// Bad coordinates or inconsistent snapshot. Do not retry with the same input.
    Invalid,
}

#[derive(Clone, Copy)]
struct Rect {
    lo: Xz,
    hi: Xz,
}

impl Rect {
    fn region(key: Xz) -> Self {
        let lo = key.map(|v| v * REGION);
        Self {
            lo,
            hi: lo.map(|v| v + REGION - 1),
        }
    }

    fn between(a: Xz, b: Xz) -> Self {
        Self {
            lo: [a[0].min(b[0]), a[1].min(b[1])],
            hi: [a[0].max(b[0]), a[1].max(b[1])],
        }
    }
    fn expand(self, r: i32) -> Self {
        Self {
            lo: self.lo.map(|v| v - r),
            hi: self.hi.map(|v| v + r),
        }
    }
    fn contains(self, p: Xz) -> bool {
        (0..2).all(|i| (self.lo[i]..=self.hi[i]).contains(&p[i]))
    }
    fn overlaps(self, b: Self) -> bool {
        (0..2).all(|i| self.hi[i] >= b.lo[i] && self.lo[i] <= b.hi[i])
    }
    fn buckets(self) -> impl Iterator<Item = Xz> {
        let [x, z] = bucket(self.lo);
        let [u, v] = bucket(self.hi);
        (x..=u).flat_map(move |i| (z..=v).map(move |j| [i, j]))
    }
}

pub(crate) fn column_region(column: [i32; 2]) -> [i32; 2] {
    column.map(|v| v.div_euclid(REGION / CHUNK_EDGE))
}

fn bucket(p: Xz) -> Xz {
    p.map(|v| v.div_euclid(REGION))
}
fn horizontal([x, _, z]: [i32; 3]) -> Xz {
    [x, z]
}
fn distance(a: Xz, b: Xz) -> i32 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).abs()
}
fn rank([a, b]: Pair) -> (i32, Pair) {
    (distance(a, b), [a, b])
}

// Keep the smallest keys in order, dropping any overflow at the last slot.
fn keep_best<T: Ord>(slots: &mut [Option<T>], mut candidate: T) {
    for slot in slots {
        let Some(current) = slot else {
            *slot = Some(candidate);
            return;
        };
        if candidate < *current {
            std::mem::swap(current, &mut candidate);
        }
    }
}

fn nearest<'a>(
    center: Xz,
    reach: i32,
    sites: impl Iterator<Item = &'a RoadSite>,
) -> [Option<(i32, Xz)>; NEIGHBORS] {
    let mut choices = [None; NEIGHBORS];
    for site in sites {
        let d = distance(center, site.center);
        if d > 0 && d <= reach {
            keep_best(&mut choices, (d, site.center));
        }
    }
    choices
}

impl RoadSite {
    fn bounds(&self) -> Rect {
        Rect::between(self.center, self.center).expand(self.radius)
    }
    fn valid(&self, region: Xz, world: RoadBounds) -> bool {
        if bucket(self.center) != region
            || !(1..=RADIUS).contains(&self.radius)
            || self.exits.len() > GATES
        {
            return false;
        }
        let r = self.bounds();
        if (0..2).any(|i| r.lo[i] < -world.limit || r.hi[i] >= world.limit) {
            return false;
        }
        self.exits.iter().all(|g| {
            let [x, y, z] = g.at;
            let [dx, dz] = g.outward;
            if !matches!(g.outward, [1, 0] | [-1, 0] | [0, 1] | [0, -1])
                || !(1..world.height - 3).contains(&y)
                || !r.contains([x, z])
            {
                return false;
            }
            !r.contains([x + dx, z + dz])
                && r.contains([x + dz, z - dx])
                && r.contains([x - dz, z + dx])
        })
    }
}

// FIFO of immutable results, including empty buckets, failed attempts and
// empty patches. Locks cover only lookup/publication. A concurrent miss may
// duplicate computation; neither contention nor eviction changes an answer.
type Fifo<K, V> = (BTreeMap<K, V>, VecDeque<K>);
struct Cache<K, V, const CAP: usize>(Mutex<Fifo<K, V>>);

impl<K: Ord + Copy, V: Clone, const CAP: usize> Cache<K, V, CAP> {
    #[cfg(test)]
    fn occupancy(&self) -> usize {
        let cache = self.0.lock().unwrap();
        assert_eq!(cache.0.len(), cache.1.len());
        assert!(cache.0.len() <= CAP);
        cache.0.len()
    }

    fn new() -> Self {
        Self(Mutex::new((BTreeMap::new(), VecDeque::new())))
    }
    fn get(&self, key: K) -> Option<V> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .0
            .get(&key)
            .cloned()
    }
    fn put(&self, key: K, value: V) {
        let mut cache = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (map, keys) = &mut *cache;
        if map.contains_key(&key) {
            return;
        }
        if map.len() == CAP {
            if let Some(first) = keys.pop_front() {
                map.remove(&first);
            }
        }
        keys.push_back(key);
        map.insert(key, value);
    }
}

type Sites = Arc<[RoadSite]>;
type Route = Arc<RoadRoute>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RoadRules {
    // Original v26 ranked the guide but then discarded its mutual edge.
    Legacy = 1,
    IndependentGuide = 2,
}

pub(crate) struct RoadNetwork {
    seed: u64,
    pub rules: RoadRules,
    trail: Option<Xz>,
    world: RoadBounds,
    source: Box<dyn RoadSnapshot>,
    sites: Cache<Xz, Sites, 576>,
    attempts: Cache<(Pair, [Gate; 2]), Option<Route>, 256>,
    patches: Cache<Xz, Arc<RoadPatch>, 64>,
}

/// The same whole-road Arc is shared across columns. Only write the requested
/// column, not the whole footprint. Pair queries are for inspecting one edge.
#[derive(Default)]
pub(crate) struct RoadPatch {
    pub roads: BTreeMap<Pair, Route>,
    steps: BTreeMap<Xz, u8>,
    region: Option<Xz>,
    columns: BTreeMap<Xz, Vec<RoadTile>>,
}

impl RoadPatch {
    // Keep the entire route for inspection, but index only this region's tiles.
    fn accept(&mut self, pair: Pair, route: &Route) {
        if let Some(region) = self.region {
            let bounds = Rect::region(region);
            for &tile in route.footprint() {
                let p = horizontal(tile.pos);
                if bounds.contains(p) {
                    if let Some(step) = route.riser(tile.pos) {
                        self.steps.insert(p, step);
                    }
                    self.columns
                        .entry(p.map(|v| v.div_euclid(CHUNK_EDGE)))
                        .or_default()
                        .push(tile);
                }
            }
        }
        self.roads.insert(pair, route.clone());
    }

    pub fn step(&self, p: Xz) -> Option<u8> {
        self.steps.get(&p).copied()
    }
    /// None for a different region or a pair-only inspection. Only a
    /// successful region query can authorize an empty column.
    pub fn in_column(&self, column: Xz) -> Option<&[RoadTile]> {
        if self.region != Some(column_region(column)) {
            return None;
        }
        Some(self.columns.get(&column).map_or(&[], Vec::as_slice))
    }
}

impl RoadNetwork {
    #[cfg(test)]
    pub(crate) fn occupancy(&self) -> [usize; 3] {
        [
            self.sites.occupancy(),
            self.attempts.occupancy(),
            self.patches.occupancy(),
        ]
    }

    fn eligible_neighbor(&self, site: &RoadSite) -> bool {
        !site.exits.is_empty()
            && (self.rules == RoadRules::Legacy || self.trail != Some(site.center))
    }

    pub fn new(
        seed: u64,
        rules: RoadRules,
        world: RoadBounds,
        source: impl RoadSnapshot + 'static,
    ) -> Result<Self, NetworkError> {
        if !(1..=WORLD_LIMIT).contains(&world.limit) || world.height < 5 {
            return Err(NetworkError::Invalid);
        }
        Ok(Self {
            seed,
            rules,
            trail: source.trailhead(),
            world,
            source: Box::new(source),
            sites: Cache::new(),
            attempts: Cache::new(),
            patches: Cache::new(),
        })
    }

    pub fn cached(&self, c: Xz) -> Option<Arc<RoadPatch>> {
        self.patches.get(column_region(c))
    }

    /// Column coordinates, not block origins. A patch covers 12x12 columns.
    pub fn column(&self, column: Xz) -> Result<RoadJob<'_>, NetworkError> {
        let n = self.world.limit;
        let range = (-n).div_euclid(CHUNK_EDGE)..=(n - 1).div_euclid(CHUNK_EDGE);
        if column.iter().any(|c| !range.contains(c)) {
            return Err(NetworkError::Invalid);
        }
        Ok(RoadJob::new(self, Query::Region(column_region(column))))
    }

    /// Same eligibility and conflict decisions as a patch, in either order.
    #[cfg(test)]
    pub fn pair(&self, a: Xz, b: Xz) -> Result<RoadJob<'_>, NetworkError> {
        if a == b
            || [a, b]
                .into_iter()
                .flatten()
                .any(|v| !(-self.world.limit..self.world.limit).contains(&v))
            || distance(a, b) > REACH
        {
            return Err(NetworkError::Invalid);
        }
        Ok(RoadJob::new(self, Query::Pair([a.min(b), a.max(b)])))
    }
}

struct Edge {
    pair: Pair,
    options: Vec<[Gate; 2]>,
}

impl Edge {
    fn new(a: &RoadSite, b: &RoadSite) -> Self {
        let mut best = [None; TRIES];
        for &x in &a.exits {
            for &z in &b.exits {
                let d = distance(horizontal(x.at), horizontal(z.at));
                if d <= MAX_DISTANCE as i32 {
                    keep_best(&mut best, (d, [x, z]));
                }
            }
        }
        Self {
            pair: [a.center, b.center],
            options: best.into_iter().flatten().map(|(_, gates)| gates).collect(),
        }
    }
    fn may_touch(&self, rect: Rect) -> bool {
        self.options.iter().any(|[a, b]| {
            Rect::between(horizontal(a.at), horizontal(b.at))
                .expand(MARGIN)
                .overlaps(rect)
        })
    }
}

// Keep the request's site windows across polls, including after FIFO eviction.
struct Planner<'a> {
    net: &'a RoadNetwork,
    local: BTreeMap<Xz, Sites>,
}

impl Planner<'_> {
    fn load(&mut self, window: Rect, reads: &mut usize) -> Result<(), NetworkError> {
        let n = self.net.world.limit;
        let world = Rect {
            lo: [-n; 2],
            hi: [n - 1; 2],
        };
        for key in window.buckets() {
            if self.local.contains_key(&key) {
                continue;
            }
            if !world.overlaps(Rect::region(key)) {
                continue;
            }
            let sites = if let Some(hit) = self.net.sites.get(key) {
                hit
            } else {
                if *reads == 0 {
                    return Err(NetworkError::Yield);
                }
                *reads -= 1;
                let mut v = self
                    .net
                    .source
                    .sites(key)
                    .ok_or(NetworkError::Unavailable)?;
                if v.len() > SITES || v.iter().any(|s| !s.valid(key, self.net.world)) {
                    return Err(NetworkError::Invalid);
                }
                v.sort_by_key(|s| s.center);
                if v.windows(2).any(|w| w[0].center == w[1].center) {
                    return Err(NetworkError::Invalid);
                }
                for s in &mut v {
                    s.exits.sort();
                    s.exits.dedup();
                }
                let sites: Sites = v.into();
                self.net.sites.put(key, sites.clone());
                sites
            };
            self.local.insert(key, sites);
        }
        Ok(())
    }

    fn bucket_sites(&self, window: Rect) -> impl Iterator<Item = &RoadSite> {
        window
            .buckets()
            .filter_map(|k| self.local.get(&k))
            .flat_map(|sites| sites.iter())
    }

    fn site(&self, center: Xz) -> Option<&RoadSite> {
        self.local
            .get(&bucket(center))?
            .iter()
            .find(|s| s.center == center)
    }

    // A road can leave its endpoints' rectangle by at most half the detour
    // plus one shoulder. Thus both centers must be inside 'owners'. First
    // reject pairs already outranked locally. More neighbors outside this
    // window can only remove nominations, never create one.
    fn candidates(
        &mut self,
        rect: Rect,
        reads: &mut usize,
    ) -> Result<VecDeque<Edge>, NetworkError> {
        let owners = rect.expand(REACH + RADIUS + MARGIN);
        self.load(owners, reads)?;
        // Two mutual nearest neighbors bound each site's degree. Center
        // coordinates break ties independently of discovery or input order.
        let mut picks = BTreeMap::new();
        let eligible = |s: &&RoadSite| self.net.eligible_neighbor(s) && owners.contains(s.center);
        for a in self.bucket_sites(owners).filter(eligible) {
            let window = Rect::between(a.center, a.center).expand(REACH);
            let nearby = nearest(a.center, REACH, self.bucket_sites(window).filter(eligible));
            picks.insert(a.center, (a, nearby));
        }
        let mut edges = Vec::new();
        for (&center, (a, choices)) in &picks {
            for &(d, other) in choices.iter().flatten() {
                if other <= center {
                    continue;
                }
                if let Some((b, reverse)) = picks.get(&other) {
                    if reverse.contains(&Some((d, center)))
                        && !self.net.trail.is_some_and(|p| [center, other].contains(&p))
                    {
                        let edge = Edge::new(a, b);
                        if edge.may_touch(rect) {
                            edges.push(edge);
                        }
                    }
                }
            }
        }
        // The isolated start can nominate two connections even if the
        // settlements already prefer closer neighbors. Load its whole window
        // before selecting either, independently of the requesting column.
        const GUIDE_REACH: i32 = 3 * REGION;
        if let Some(g) = self
            .net
            .trail
            .filter(|&p| rect.expand(GUIDE_REACH + RADIUS + MARGIN).contains(p))
        {
            let window = Rect::between(g, g).expand(GUIDE_REACH + RADIUS + MARGIN);
            self.load(window, reads)?;
            if let Some(guide) = self.site(g).filter(|s| !s.exits.is_empty()) {
                let available = self.bucket_sites(window).filter(|s| !s.exits.is_empty());
                for (_, center) in nearest(g, GUIDE_REACH, available).into_iter().flatten() {
                    let s = self.site(center).ok_or(NetworkError::Invalid)?;
                    let e = if g < s.center {
                        Edge::new(guide, s)
                    } else {
                        Edge::new(s, guide)
                    };
                    if e.may_touch(rect) && !edges.iter().any(|x| x.pair == e.pair) {
                        edges.push(e)
                    }
                }
            }
        }
        edges.sort_by_key(|e| rank(e.pair));
        let mut confirmed = VecDeque::new();
        for e in edges {
            let [a, b] = e.pair;
            // Include the full nomination windows and every reservation
            // along either attempted path (2*RADIUS+MARGIN <= REACH).
            self.load(Rect::between(a, b).expand(REACH), reads)?;
            if self.net.trail.is_some_and(|p| e.pair.contains(&p))
                || (self.nominates(a, b) && self.nominates(b, a))
            {
                confirmed.push_back(e);
            }
        }
        Ok(confirmed)
    }

    fn nominates(&self, a: Xz, b: Xz) -> bool {
        let order = (distance(a, b), b);
        self.bucket_sites(Rect::between(a, a).expand(REACH))
            .filter(|s| {
                self.net.eligible_neighbor(s)
                    && s.center != a
                    && (distance(a, s.center), s.center) < order
            })
            .nth(NEIGHBORS - 1)
            .is_none()
    }

    // Leave the current gate pair in place on Yield or Unavailable. Only a
    // definitive failure advances the edge to its next choice.
    fn raw(&self, edge: &mut Edge, search: &mut bool) -> Result<Option<Route>, NetworkError> {
        while let Some(&gates) = edge.options.first() {
            let route = if let Some(hit) = self.net.attempts.get((edge.pair, gates)) {
                hit
            } else {
                if !*search {
                    return Err(NetworkError::Yield);
                }
                *search = false;
                let route = attempt(self.net, &self.local, edge.pair, gates)?;
                self.net.attempts.put((edge.pair, gates), route.clone());
                route
            };
            if route.is_some() {
                return Ok(route);
            }
            edge.options.remove(0);
        }
        Ok(None)
    }
}

// Identical dry surfaces form a real junction. Reject an entire route
// for grade conflicts, overlapping bridges or inconsistent risers.
fn conflict(a: &RoadRoute, b: &RoadRoute) -> bool {
    let mut right = b.footprint().iter().peekable();
    for left in a.footprint() {
        let p = horizontal(left.pos);
        while right.peek().is_some_and(|t| horizontal(t.pos) < p) {
            right.next();
        }
        if let Some(other) = right.peek().filter(|t| horizontal(t.pos) == p) {
            if left.bridge || left != *other || a.riser(left.pos) != b.riser(left.pos) {
                return true;
            }
        }
    }
    false
}

fn attempt(
    net: &RoadNetwork,
    local: &BTreeMap<Xz, Sites>,
    pair: Pair,
    gates: [Gate; 2],
) -> Result<Option<Route>, NetworkError> {
    let [a, b] = gates;
    let area = Rect::between(horizontal(a.at), horizontal(b.at)).expand(MARGIN);
    // Each surface lookup sees only reservations overlapping its bucket.
    let mut index: BTreeMap<Xz, Vec<&RoadSite>> = BTreeMap::new();
    for site in area
        .expand(RADIUS)
        .buckets()
        .filter_map(|k| local.get(&k))
        .flat_map(|v| v.iter())
    {
        if site.bounds().overlaps(area) {
            for key in site.bounds().buckets() {
                index.entry(key).or_default().push(site);
            }
        }
    }
    let mut unknown = false;
    let result = plan_road(net.seed, a.at, b.at, net.world, |x, z| {
        use RoadSurface::*;
        let p = [x, z];
        if unknown {
            return Blocked;
        }
        let mut grade = None;
        if let Some(reservations) = index.get(&bucket(p)) {
            for s in reservations {
                if !s.bounds().contains(p) {
                    continue;
                }
                let Some(i) = pair.iter().position(|&c| c == s.center) else {
                    return Blocked;
                };
                let gate = gates[i];
                let [gx, y, gz] = gate.at;
                let [dx, dz] = gate.outward;
                if grade.is_some()
                    || distance(p, [gx, gz]) > 1
                    || (x - gx) * dx + (z - gz) * dz != 0
                {
                    return Blocked;
                }
                grade = Some(y);
            }
        }
        match (net.source.surface(p), grade) {
            (None, _) => {
                unknown = true;
                Blocked
            }
            (Some(Land(h)), Some(y))
                if (1..net.world.height).contains(&h) && h.abs_diff(y) <= EARTHWORK =>
            {
                Land(y)
            }
            (Some(_), Some(_)) => Blocked,
            (Some(s), None) => s,
        }
    });
    if unknown {
        return Err(NetworkError::Unavailable);
    }
    // Only deterministic hard routing failures are negative-cacheable.
    Ok(result.ok().map(Arc::new))
}
