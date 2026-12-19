//! Deterministic local roads. One RoadNetwork per immutable generation snapshot.
//! Poll a job off the simulation thread. Only Ok is a complete decision: never
//! paint or persist a missing road on Yield, Unavailable or invalid input.
use super::road_route::{
    plan_road, RoadBounds, RoadRoute, RoadSurface, RoadTile, EARTHWORK, MAX_DETOUR, MAX_DISTANCE,
};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

type Xz = [i32; 2];
type Pair = [Xz; 2];
pub(crate) const REGION: i32 = 192;
const REACH: i32 = 2 * REGION;
const RADIUS: i32 = 80;
const MARGIN: i32 = MAX_DETOUR as i32 / 2 + 1; // out and back, plus shoulder
const SITES: usize = 6;
const GATES: usize = 8;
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
    pub fn step(&self, p: Xz) -> Option<u8> {
        self.steps.get(&p).copied()
    }
    /// None for a different region or a pair-only inspection. Only a
    /// successful region query can authorize an empty column.
    pub fn in_column(&self, column: Xz) -> Option<&[RoadTile]> {
        if self.region != Some(column.map(|v| v.div_euclid(REGION / 16))) {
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
        if !(1..=32768).contains(&world.limit) || world.height < 5 {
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
        self.patches.get(c.map(|v| v.div_euclid(REGION / 16)))
    }

    /// Column coordinates, not block origins. A patch covers 12x12 columns.
    pub fn column(&self, column: Xz) -> Result<RoadJob<'_>, NetworkError> {
        let n = self.world.limit;
        if column
            .iter()
            .any(|&c| !((-n).div_euclid(16)..=(n - 1).div_euclid(16)).contains(&c))
        {
            return Err(NetworkError::Invalid);
        }
        let key = column.map(|v| v.div_euclid(REGION / 16));
        let lo = key.map(|v| v * REGION);
        Ok(RoadJob::new(
            self,
            Rect {
                lo,
                hi: lo.map(|v| v + REGION - 1),
            },
            Some(key),
        ))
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
        let mut job = RoadJob::new(self, Rect::between(a, b), None);
        job.only = Some([a.min(b), a.max(b)]);
        Ok(job)
    }
}

struct Edge {
    pair: Pair,
    options: Vec<[Gate; 2]>,
}

impl Edge {
    fn new(a: &RoadSite, b: &RoadSite) -> Self {
        let mut options = Vec::new();
        for &x in &a.exits {
            for &z in &b.exits {
                if distance(horizontal(x.at), horizontal(z.at)) <= MAX_DISTANCE as i32 {
                    options.push([x, z]);
                }
            }
        }
        options.sort_by_key(|&[x, z]| (distance(horizontal(x.at), horizontal(z.at)), [x, z]));
        options.truncate(TRIES);
        Self {
            pair: [a.center, b.center],
            options,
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

struct Check {
    pair: Pair,
    route: Route,
    competitors: Option<VecDeque<Edge>>,
}

/// Per-request progress survives cache eviction. Drop to cancel. A poll
/// fetches at most 24 new buckets and runs at most one bounded route search.
pub(crate) struct RoadJob<'a> {
    net: &'a RoadNetwork,
    rect: Rect,
    key: Option<Xz>,
    only: Option<Pair>,
    local: BTreeMap<Xz, Sites>,
    todo: Option<VecDeque<Edge>>,
    check: Option<Check>,
    patch: RoadPatch,
    done: Option<Arc<RoadPatch>>,
}
impl<'a> RoadJob<'a> {
    fn new(net: &'a RoadNetwork, rect: Rect, key: Option<Xz>) -> Self {
        Self {
            net,
            rect,
            key,
            only: None,
            local: BTreeMap::new(),
            todo: None,
            check: None,
            patch: RoadPatch {
                region: key,
                ..Default::default()
            },
            done: None,
        }
    }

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
            let lo = key.map(|v| v * REGION);
            if !world.overlaps(Rect {
                lo,
                hi: lo.map(|v| v + REGION - 1),
            }) {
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
        for a in owners
            .buckets()
            .filter_map(|k| self.local.get(&k))
            .flat_map(|v| v.iter())
        {
            if !self.net.eligible_neighbor(a) || !owners.contains(a.center) {
                continue;
            }
            let mut nearby = Vec::new();
            for b in Rect::between(a.center, a.center)
                .expand(REACH)
                .buckets()
                .filter_map(|k| self.local.get(&k))
                .flat_map(|v| v.iter())
            {
                let d = distance(a.center, b.center);
                if d > 0 && d <= REACH && self.net.eligible_neighbor(b) && owners.contains(b.center)
                {
                    nearby.push((d, b.center));
                }
            }
            nearby.sort_unstable();
            nearby.truncate(2);
            picks.insert(a.center, (a, nearby));
        }
        let mut edges = Vec::new();
        for (&center, (a, choices)) in &picks {
            for &(d, other) in choices {
                if other <= center {
                    continue;
                }
                if let Some((b, reverse)) = picks.get(&other) {
                    if reverse.contains(&(d, center))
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
            let mut available = window
                .buckets()
                .filter_map(|k| self.local.get(&k))
                .flat_map(|s| s.iter())
                .filter(|s| !s.exits.is_empty() && distance(s.center, g) <= GUIDE_REACH)
                .collect::<Vec<_>>();
            available.sort_by_key(|s| (distance(s.center, g), s.center));
            if let Some(&guide) = available.first().filter(|s| s.center == g) {
                for &s in available.iter().skip(1).take(2) {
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
        Rect::between(a, a)
            .expand(REACH)
            .buckets()
            .filter_map(|k| self.local.get(&k))
            .flat_map(|v| v.iter())
            .filter(|s| {
                self.net.eligible_neighbor(s)
                    && s.center != a
                    && (distance(a, s.center), s.center) < order
            })
            .nth(1)
            .is_none()
    }

    pub fn poll(&mut self) -> Result<Arc<RoadPatch>, NetworkError> {
        if let Some(hit) = self
            .done
            .clone()
            .or_else(|| self.key.and_then(|k| self.net.patches.get(k)))
        {
            return Ok(hit);
        }
        let mut reads = 24;
        let mut search = true;
        if self.todo.is_none() {
            let mut edges = self.candidates(self.rect, &mut reads)?;
            if let Some(pair) = self.only {
                edges.retain(|e| e.pair == pair);
            }
            self.todo = Some(edges);
        }
        // Bound cheap warm-cache operations as well as expensive searches.
        for _ in 0..32 {
            if self.check.is_none() {
                let Some(edge) = self.todo.as_mut().and_then(|q| q.front_mut()) else {
                    let result = Arc::new(std::mem::take(&mut self.patch));
                    if let Some(key) = self.key {
                        self.net.patches.put(key, result.clone());
                    }
                    self.done = Some(result.clone());
                    return Ok(result);
                };
                let route = raw(self.net, &self.local, edge, &mut search)?;
                let pair = edge.pair;
                self.todo.as_mut().unwrap().pop_front();
                if let Some(route) = route {
                    if self.only.is_some()
                        || route
                            .footprint()
                            .iter()
                            .any(|t| self.rect.contains(horizontal(t.pos)))
                    {
                        self.check = Some(Check {
                            pair,
                            route,
                            competitors: None,
                        });
                    }
                }
                continue;
            }
            let check = self.check.as_ref().unwrap();
            if check.competitors.is_none() {
                let pair = check.pair;
                let mut bounds = Rect::between(pair[0], pair[0]);
                for tile in check.route.footprint() {
                    let p = horizontal(tile.pos);
                    for (i, v) in p.into_iter().enumerate() {
                        bounds.lo[i] = bounds.lo[i].min(v);
                        bounds.hi[i] = bounds.hi[i].max(v);
                    }
                }
                let mut earlier = self.candidates(bounds, &mut reads)?;
                earlier.retain(|e| rank(e.pair) < rank(pair));
                self.check.as_mut().unwrap().competitors = Some(earlier);
            }
            let check = self.check.as_mut().unwrap();
            let earlier = check.competitors.as_mut().unwrap();
            // Compare whole raw routes, never previously accepted columns.
            // A better raw edge vetoes the entire lower-priority edge even
            // if it too loses elsewhere. This keeps the dependency one hop.
            if let Some(edge) = earlier.front_mut() {
                let other = raw(self.net, &self.local, edge, &mut search)?;
                earlier.pop_front();
                if other.is_some_and(|r| conflict(&check.route, &r)) {
                    self.check = None;
                }
                continue;
            }
            let check = self.check.take().unwrap();
            if self.key.is_some() {
                for &tile in check.route.footprint() {
                    let p = horizontal(tile.pos);
                    if self.rect.contains(p) {
                        if let Some(b) = check.route.riser(tile.pos) {
                            self.patch.steps.insert(p, b);
                        }
                        self.patch
                            .columns
                            .entry(p.map(|v| v.div_euclid(16)))
                            .or_default()
                            .push(tile);
                    }
                }
            }
            self.patch.roads.insert(check.pair, check.route);
        }
        Err(NetworkError::Yield)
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

fn raw(
    net: &RoadNetwork,
    local: &BTreeMap<Xz, Sites>,
    edge: &mut Edge,
    search: &mut bool,
) -> Result<Option<Route>, NetworkError> {
    while let Some(&gates) = edge.options.first() {
        let route = if let Some(hit) = net.attempts.get((edge.pair, gates)) {
            hit
        } else {
            if !*search {
                return Err(NetworkError::Yield);
            }
            *search = false;
            let route = attempt(net, local, edge.pair, gates)?;
            net.attempts.put((edge.pair, gates), route.clone());
            route
        };
        if route.is_some() {
            return Ok(route);
        }
        edge.options.remove(0);
    }
    Ok(None)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
    use RoadSurface::*;

    const WORLD: RoadBounds = RoadBounds {
        limit: 32768,
        height: 128,
    };
    const EAST: Xz = [1, 0];
    const WEST: Xz = [-1, 0];
    fn site([x, z]: Xz, radius: i32, directions: &[Xz]) -> RoadSite {
        RoadSite {
            center: [x, z],
            radius,
            exits: directions
                .iter()
                .map(|&[dx, dz]| Gate {
                    at: [x + radius * dx, 25, z + radius * dz],
                    outward: [dx, dz],
                })
                .collect(),
        }
    }
    struct Snapshot {
        buckets: BTreeMap<Xz, Vec<RoadSite>>,
        get: Box<dyn Fn(Xz) -> Option<RoadSurface> + Send + Sync>,
    }
    impl RoadSnapshot for Snapshot {
        fn sites(&self, key: Xz) -> Option<Vec<RoadSite>> {
            Some(self.buckets.get(&key).cloned().unwrap_or_default())
        }
        fn surface(&self, p: Xz) -> Option<RoadSurface> {
            (self.get)(p)
        }
    }
    fn network(
        seed: u64,
        sites: Vec<RoadSite>,
        get: impl Fn(Xz) -> Option<RoadSurface> + Send + Sync + 'static,
    ) -> RoadNetwork {
        let mut buckets = BTreeMap::<Xz, Vec<RoadSite>>::new();
        for s in sites {
            buckets.entry(bucket(s.center)).or_default().push(s);
        }
        RoadNetwork::new(
            seed,
            RoadRules::IndependentGuide,
            WORLD,
            Snapshot {
                buckets,
                get: Box::new(get),
            },
        )
        .unwrap()
    }
    fn finish(mut job: RoadJob<'_>) -> Arc<RoadPatch> {
        for _ in 0..256 {
            match job.poll() {
                Ok(p) => return p,
                Err(NetworkError::Yield) => (),
                Err(e) => panic!("unexpected snapshot error {e:?}"),
            }
        }
        panic!("bounded fixture did not terminate")
    }

    #[test]
    fn negative_seams_bridge_and_whole_edge_reuse() {
        let pair = [[-230, -16], [111, -16]];
        for seed in [0, 17, 12345, u64::MAX] {
            let calls = Arc::new(AtomicUsize::new(0));
            let count = calls.clone();
            let n = network(
                seed,
                vec![site(pair[1], 24, &[WEST]), site(pair[0], 62, &[EAST])],
                move |[x, _]| {
                    count.fetch_add(1, Relaxed);
                    Some(if (-5..5).contains(&x) {
                        Water(24)
                    } else {
                        Land(25)
                    })
                },
            );
            let p = finish(n.pair(pair[1], pair[0]).unwrap());
            let route = &p.roads[&pair];
            assert!(p.in_column([-1, -1]).is_none());
            let before = calls.load(Relaxed);
            assert!(before > 0 && before <= 16384);
            assert_eq!(
                route.centerline.iter().filter(|s| s.center.bridge).count(),
                10
            );
            assert_eq!(route.centerline[0].center.pos, [-168, 25, -16]);
            assert_eq!(route.centerline.last().unwrap().center.pos, [87, 25, -16]);
            let f = finish(n.pair(pair[0], pair[1]).unwrap());
            assert!(Arc::ptr_eq(route, &f.roads[&pair]));
            let mut total = 0;
            for x in (-11..=5).rev() {
                for z in [-1, -2] {
                    let patch = finish(n.column([x, z]).unwrap());
                    assert!(Arc::ptr_eq(route, &patch.roads[&pair]));
                    let tiles = patch.in_column([x, z]).unwrap();
                    assert!(patch.in_column([x + 12, z]).is_none());
                    assert_eq!(tiles, route.in_column([x, z]).collect::<Vec<_>>());
                    total += tiles.len();
                }
            }
            assert_eq!(total, route.footprint().len());
            assert_eq!(calls.load(Relaxed), before);
        }
    }

    #[test]
    fn three_settlements_share_a_town_but_not_an_exit() {
        let [a, b, c] = [[-110, 10], [0, 10], [105, 10]];
        let mut sites = vec![
            site(a, 24, &[EAST]),
            site(b, 48, &[EAST, WEST]),
            site(c, 1, &[WEST]),
        ];
        let n = network(2, sites.clone(), |_| Some(Land(25)));
        let p = finish(n.column([0, 0]).unwrap());
        let q = finish(n.column([-1, 0]).unwrap());
        assert!(q.roads.contains_key(&[a, b]));
        assert!(p.roads.contains_key(&[b, c]));
        assert_eq!(p.roads[&[a, c]], q.roads[&[a, c]]);
        assert!(p.roads[&[a, c]]
            .footprint()
            .iter()
            .all(|t| !sites[1].bounds().contains(horizontal(t.pos))));
        sites.reverse();
        sites[1].exits.reverse();
        let reversed = network(2, sites, |_| Some(Land(25)));
        assert_eq!(q.roads, finish(reversed.column([-1, 0]).unwrap()).roads);
        assert_eq!(p.columns, finish(reversed.column([0, 0]).unwrap()).columns);
    }

    #[test]
    fn flat_shared_gate_creates_a_junction() {
        let [a, b, c] = [[-51, 5], [12, 5], [170, 44]];
        let sites = vec![
            site(a, 3, &[EAST]),
            site(b, 3, &[WEST]),
            site(c, 3, &[WEST]),
        ];
        let n = network(4, sites.clone(), |_| Some(Land(25)));
        assert!(finish(n.pair(c, a).unwrap()).roads.contains_key(&[a, c]));
        let earlier = finish(n.pair(a, b).unwrap());
        assert!(earlier.roads.contains_key(&[a, b]));
        let p = finish(n.column([10, 2]).unwrap());
        assert!(!p.in_column([10, 2]).unwrap().is_empty());
        let other = network(4, sites, |_| Some(Land(25)));
        assert_eq!(p.columns, finish(other.column([10, 2]).unwrap()).columns);
        assert!(finish(other.pair(a, c).unwrap())
            .roads
            .contains_key(&[a, c]));
    }

    #[test]
    fn protected_gate_falls_back_and_non_participating_site_stays_reserved() {
        let a = [-130, 0];
        let b = [120, 0];
        let obstacle = site([0, 0], 12, &[]);
        let reserved = obstacle.bounds();
        let sites = vec![site(a, 24, &[EAST, [0, 1]]), obstacle, site(b, 24, &[WEST])];
        let n = network(7, sites, |p| {
            Some(if p == [-106, 1] { Blocked } else { Land(25) })
        });
        let result = finish(n.pair(a, b).unwrap());
        let r = &result.roads[&[a, b]];
        assert_eq!(r.centerline[0].center.pos, [-130, 25, 24]);
        assert!(r
            .footprint()
            .iter()
            .all(|t| !reserved.contains(horizontal(t.pos))));
        assert_eq!(n.attempts.0.lock().unwrap().0.len(), 2);
    }

    #[test]
    fn temporary_unknown_is_never_published_and_eviction_is_harmless() {
        let missing = Arc::new(AtomicBool::new(true));
        let flag = missing.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let a = [-45, -8];
        let b = [51, -8];
        let n = network(
            9,
            vec![site(a, 4, &[EAST]), site(b, 4, &[WEST])],
            move |p| {
                counter.fetch_add(1, Relaxed);
                if p == [0, -8] && flag.load(Relaxed) {
                    None
                } else {
                    Some(Land(25))
                }
            },
        );
        let mut job = n.column([-1, -1]).unwrap();
        assert!(matches!(job.poll(), Err(NetworkError::Yield)));
        for _ in 0..16 {
            if !matches!(job.poll(), Err(NetworkError::Yield)) {
                break;
            }
        }
        assert!(matches!(job.poll(), Err(NetworkError::Unavailable)));
        assert!(n.patches.0.lock().unwrap().0.is_empty());
        assert!(n.attempts.0.lock().unwrap().0.is_empty());
        missing.store(false, Relaxed);
        let p = finish(job);
        let before = calls.load(Relaxed);
        assert!(Arc::ptr_eq(
            &p,
            &n.column([-2, -1]).unwrap().poll().unwrap()
        ));
        assert_eq!(before, calls.load(Relaxed));
        for i in 0..85 {
            finish(n.column([120 + i * 12, 0]).unwrap());
        }
        assert_eq!(n.patches.0.lock().unwrap().0.len(), 64);
        assert_eq!(n.sites.0.lock().unwrap().0.len(), 576);
        let q = finish(n.column([-1, -1]).unwrap());
        assert!(!Arc::ptr_eq(&p, &q));
        assert_eq!(p.columns, q.columns);
        assert!(Arc::ptr_eq(&p.roads[&[a, b]], &q.roads[&[a, b]]));
        assert_eq!(before, calls.load(Relaxed));
    }

    #[test]
    fn failures_cached_and_unavailable_sites_retry() {
        struct Frozen(AtomicUsize, AtomicUsize);
        impl RoadSnapshot for Arc<Frozen> {
            fn sites(&self, k: Xz) -> Option<Vec<RoadSite>> {
                if self.0.fetch_add(1, Relaxed) == 0 {
                    return None;
                }
                Some(if k == [0, 0] {
                    vec![site([20, 0], 1, &[EAST]), site([70, 0], 1, &[WEST])]
                } else {
                    vec![]
                })
            }
            fn surface(&self, p: Xz) -> Option<RoadSurface> {
                self.1.fetch_add(1, Relaxed);
                Some(if p == [69, 0] { Blocked } else { Land(25) })
            }
        }
        let source = Arc::new(Frozen(AtomicUsize::new(0), AtomicUsize::new(0)));
        let n = RoadNetwork::new(1, RoadRules::IndependentGuide, WORLD, source.clone()).unwrap();
        let mut j = n.pair([20, 0], [70, 0]).unwrap();
        assert!(matches!(j.poll(), Err(NetworkError::Unavailable)));
        assert!(finish(j).roads.is_empty());
        let reads = source.1.load(Relaxed);
        assert!(reads > 0);
        assert!(finish(n.pair([70, 0], [20, 0]).unwrap()).roads.is_empty());
        assert_eq!(source.1.load(Relaxed), reads);
        let cache = Cache::<usize, Option<usize>, 2>::new();
        for i in 0..3 {
            cache.put(i, None);
        }
        assert_eq!(cache.get(0), None);
        assert_eq!(cache.get(1), Some(None));
    }

    #[test]
    fn crossing_and_parallel_footprints_consider_shoulders() {
        let flat = |a, b| plan_road(0, a, b, WORLD, |_, _| Land(25)).unwrap();
        let road = flat([-130, 25, 0], [130, 25, 0]);
        let across = flat([30, 25, -70], [30, 25, 110]);
        assert!(!conflict(&road, &across) && !conflict(&across, &road));
        let high = plan_road(0, [30, 26, -70], [30, 26, 110], WORLD, |_, _| Land(26)).unwrap();
        assert!(conflict(&road, &high));
        assert!(!conflict(&road, &flat([-30, 25, 2], [10, 25, 2])));
        assert!(!conflict(&road, &flat([-30, 25, 3], [10, 25, 3])));
    }

    #[test]
    fn opposite_concurrent_requests_cannot_hold_cache_locks_across_callbacks() {
        use std::sync::Barrier;
        let a = [-60, 30];
        let b = [70, 30];
        let barrier = Barrier::new(2);
        let n = network(
            43,
            vec![site(a, 3, &[EAST]), site(b, 3, &[WEST])],
            move |p| {
                if p == [-57, 30] {
                    barrier.wait();
                }
                Some(Land(25))
            },
        );
        std::thread::scope(|scope| {
            let one = scope.spawn(|| finish(n.pair(a, b).unwrap()));
            let other = finish(n.pair(b, a).unwrap());
            assert_eq!(one.join().unwrap().roads, other.roads);
            assert_eq!(other.roads.len(), 1);
        });
    }

    #[test]
    fn farther_endpoint_considers_neighbors_beyond_the_requested_region() {
        let a = [180, 10];
        let b = [550, 10];
        let n = network(
            12,
            vec![
                site(a, 1, &[EAST]),
                site(b, 1, &[WEST]),
                site([758, 10], 1, &[EAST]),
                site([820, 10], 1, &[WEST]),
            ],
            |_| Some(Land(25)),
        );
        // Only the first two sites could paint region zero, yet B's two
        // nearer neighbors outside its owner window disqualify this edge.
        let near = finish(n.column([11, 0]).unwrap());
        assert!(near.in_column([11, 0]).unwrap().is_empty());
        assert!(finish(n.pair(b, a).unwrap()).roads.is_empty());
        assert!(!finish(n.column([34, 0]).unwrap())
            .roads
            .contains_key(&[a, b]));
    }

    #[test]
    fn frozen_columns_and_saved_exits_are_scoped_to_one_snapshot() {
        let a = [-90, 0];
        let b = [90, 0];
        let sites = vec![site(a, 24, &[EAST]), site(b, 24, &[WEST])];
        let first = network(45, sites.clone(), |_| Some(Land(25)));
        let r = finish(first.pair(a, b).unwrap());
        assert!(r.roads[&[a, b]]
            .footprint()
            .iter()
            .any(|t| t.pos == [0, 25, 0]));
        let second = network(45, sites.clone(), |[x, z]| {
            Some(if [x.div_euclid(16), z.div_euclid(16)] == [0, 0] {
                Blocked
            } else {
                Land(25)
            })
        });
        let s = finish(second.pair(b, a).unwrap());
        assert!(s.roads[&[a, b]].in_column([0, 0]).next().is_none());
        let third = network(45, sites, |p| {
            Some(if p == [-66, 0] { Land(50) } else { Land(25) })
        });
        assert!(finish(third.pair(a, b).unwrap()).roads.is_empty());
    }

    #[test]
    fn malformed_inputs_are_not_published_as_empty_patches() {
        let mut bad = site([5, 5], 1, &[EAST]);
        bad.exits[0].outward = WEST;
        let n = network(2, vec![bad], |_| unreachable!());
        assert!(matches!(
            n.column([i32::MAX, 0]),
            Err(NetworkError::Invalid)
        ));
        assert!(matches!(
            n.pair([-200, 0], [200, 0]),
            Err(NetworkError::Invalid)
        ));
        let mut job = n.column([0, 0]).unwrap();
        assert!((0..16).any(|_| matches!(job.poll(), Err(NetworkError::Invalid))));
        assert!(n.patches.0.lock().unwrap().0.is_empty());
    }
}
