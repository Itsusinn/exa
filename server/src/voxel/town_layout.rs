//! Pure town planning. All coordinates are absolute, with Y on the solid
//! surface, not at the player's feet. Only roads and individual lots are graded.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

type Xz = [i32; 2];
type Xyz = [i32; 3];
type Road = BTreeMap<Xz, i32>;

// Match model::bounds and leave space for the tallest roof (cottage, +10).
const LIMIT: i32 = 32_768;
const HEIGHT: i32 = 128;
const COLUMN: i32 = 16;
/// Width in blocks. Divide absolute block coordinates with div_euclid
/// to locate neighboring candidates even outside town reservations.
pub(crate) const TOWN_REGION_EDGE: i32 = 192;
const MAX_RADIUS: i32 = 79;
// A contiguous 24x24 region window (4608 blocks per axis) has no collisions.
const CACHE_SIDE: i32 = 24;
const MAX_LOT_TRIES: usize = 48;
// Rotation of local +Z, in the same order as structures::rotate.
const FACING: [Xz; 4] = [[0, 1], [-1, 0], [0, -1], [1, 0]];

#[derive(Clone, Copy)]
pub(crate) struct TownSurface {
    pub height: i32,
    pub water: bool,
    /// Old exploration, existing structures or other non-buildable columns.
    pub protected: bool,
}

/// Geometric reservation only. Terrain or frozen exclusions may still veto
/// the whole town. The region, not the perturbed center, is its lookup key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TownCandidate {
    pub region: Xz,
    pub center: Xz,
    pub radius: i32,
}

impl TownCandidate {
    /// Inclusive block bounds. Convert both corners with div_euclid(16)
    /// when testing old columns, including any partially covered ones.
    pub fn bounds(self) -> [Xz; 2] {
        [
            self.center.map(|v| v - self.radius),
            self.center.map(|v| v + self.radius),
        ]
    }
}

struct CachedTown {
    region: Xz,
    layout: Option<Arc<TownLayout>>,
}

/// Share one planner via Arc between authority and preview. Construct a new
/// instance for each world, rule set or protection snapshot, even at the same
/// seed. Both callbacks must be immutable functions of that snapshot: never
/// inspect current exploration or return transient "not loaded" results.
pub(crate) struct TownPlanner {
    seed: u64,
    allowed: Box<dyn Fn(TownCandidate) -> bool + Send + Sync>,
    sample: Box<dyn Fn(Xz) -> Option<TownSurface> + Send + Sync>,
    slots: Vec<Mutex<Option<CachedTown>>>,
}

impl TownPlanner {
    /// `allowed` must check the entire candidate against old exploration,
    /// village/castle reservations and spawn before any terrain is sampled.
    pub fn new(
        seed: u64,
        allowed: impl Fn(TownCandidate) -> bool + Send + Sync + 'static,
        sample: impl Fn(Xz) -> Option<TownSurface> + Send + Sync + 'static,
    ) -> Self {
        Self {
            seed,
            allowed: Box::new(allowed),
            sample: Box::new(sample),
            slots: (0..CACHE_SIDE * CACHE_SIDE)
                .map(|_| Mutex::new(None))
                .collect(),
        }
    }

    /// O(1), no sampling. Road planning can enumerate neighboring region keys
    /// and request actual exits via layout only for plausible candidates.
    pub fn candidate(&self, region: Xz) -> Option<TownCandidate> {
        let valid =
            (-LIMIT).div_euclid(TOWN_REGION_EDGE)..=(LIMIT - 1).div_euclid(TOWN_REGION_EDGE);
        if !region.iter().all(|v| valid.contains(v)) {
            return None;
        }
        // Independent stream, at most +/-12 blocks from the midpoint. Even
        // radius 79 leaves at least four untouched blocks on every side.
        const JITTER: i32 = TOWN_REGION_EDGE / 2 - MAX_RADIUS - 5;
        let mut rng = Draw::at(self.seed ^ 0x6ed9_eba1_45c7_b803, region);
        let center = region.map(|v| {
            v * TOWN_REGION_EDGE + TOWN_REGION_EDGE / 2 - JITTER
                + rng.below((JITTER * 2 + 1) as u64) as i32
        });
        let (radius, _) = site_draw(self.seed, center)?;
        Some(TownCandidate {
            region,
            center,
            radius,
        })
    }

    /// Column indices, not block origins. Since 192 is a multiple of 16 and
    /// reservations stay in their own region, no neighbor search is needed.
    pub fn candidate_for_column(&self, column: Xz) -> Option<TownCandidate> {
        let site = self.candidate(column.map(|v| v.div_euclid(TOWN_REGION_EDGE / COLUMN)))?;
        let [min, max] = site.bounds();
        (0..2)
            .all(|i| (min[i].div_euclid(COLUMN)..=max[i].div_euclid(COLUMN)).contains(&column[i]))
            .then_some(site)
    }

    /// Direct-mapped, including negative entries. A distant alias replaces
    /// one slot only. Contention can duplicate a calculation but never waits
    /// for preview work or exposes a partial layout.
    pub fn layout(&self, region: Xz) -> Option<Arc<TownLayout>> {
        let site = self.candidate(region)?;
        let [x, z] = region.map(|v| v.rem_euclid(CACHE_SIDE));
        let slot = &self.slots[(x + z * CACHE_SIDE) as usize];
        if let Ok(entry) = slot.try_lock() {
            if let Some(hit) = entry.as_ref().filter(|e| e.region == region) {
                return hit.layout.clone();
            }
        }
        let layout = if (self.allowed)(site) {
            plan_town(self.seed, site.center, &self.sample).map(Arc::new)
        } else {
            None
        };
        if let Ok(mut entry) = slot.try_lock() {
            // A concurrent miss may already have published this same plan.
            if let Some(hit) = entry.as_ref().filter(|e| e.region == region) {
                return hit.layout.clone();
            }
            *entry = Some(CachedTown {
                region,
                layout: layout.clone(),
            });
        }
        layout
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TownLayout {
    pub radius: i32,
    /// Unique cells including the full three-block width, ordered by (x, z).
    pub roads: Vec<Xyz>,
    pub exits: Vec<TownExit>,
    pub lots: Vec<TownLot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TownExit {
    /// Last centerline cell inside the town. For external routing reserve the
    /// town except this cell and its two lateral neighbors at the same Y.
    /// The next cell in the outward direction is untested.
    pub at: Xyz,
    pub outward: Xz,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum BuildingUse {
    Home,
    Grocer,
    Clinic,
    Warehouse,
}

impl BuildingUse {
    pub fn template(self) -> &'static str {
        match self {
            Self::Home => "cottage",
            Self::Grocer => "grocer",
            Self::Clinic => "clinic",
            Self::Warehouse => "warehouse",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TownLot {
    pub usage: BuildingUse,
    /// Template origin and floor height. Rotate local [x,z] by [-z,x] per turn.
    pub origin: Xyz,
    pub rotation: u8,
    /// Inclusive bounds including roof and porch, all at origin.y.
    pub min: Xz,
    pub max: Xz,
    /// Threshold at local [0,0,4]. The next two blocks are the porch.
    pub entrance: Xyz,
    /// Adjacent to the porch, on the near lane of the street.
    pub street: Xyz,
}

fn offset([x, z]: Xz, [dx, dz]: Xz, n: i32) -> Xz {
    [x + dx * n, z + dz * n]
}

fn point([x, z]: Xz, y: i32) -> Xyz {
    [x, y, z]
}

// Local SplitMix64 stream. Use fixed-width draws even on 32-bit targets.
struct Draw(u64);

impl Draw {
    fn at(seed: u64, [x, z]: Xz) -> Self {
        let key = ((x as u32 as u64) << 32) | z as u32 as u64;
        Self(seed ^ key.wrapping_mul(0xd6e8feb86659fd93))
    }

    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut v = self.0;
        v = (v ^ (v >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        v = (v ^ (v >> 27)).wrapping_mul(0x94d049bb133111eb);
        (v ^ (v >> 31)) % n
    }

    fn shuffle<T>(&mut self, values: &mut [T]) {
        for i in (1..values.len()).rev() {
            let j = self.below(i as u64 + 1) as usize;
            values.swap(i, j);
        }
    }
}

// The reservation and plan must consume exactly the same first draw.
fn site_draw(seed: u64, center: Xz) -> Option<(i32, Draw)> {
    let mut rng = Draw::at(seed, center);
    let radius = 48 + rng.below((MAX_RADIUS - 48 + 1) as u64) as i32;
    center
        .iter()
        .all(|&v| (-LIMIT + radius..LIMIT - radius).contains(&v))
        .then_some((radius, rng))
}

#[derive(Clone, Copy)]
struct Street {
    start: Xz,
    turn: usize,
    length: i32,
}

impl Street {
    fn at(self, distance: i32) -> Xz {
        offset(self.start, FACING[self.turn], distance)
    }

    // Stage a whole strip before accepting it. A branch begins just beyond
    // the trunk's outer lane; all three touching pairs must be traversable.
    fn grade(
        self,
        roads: &Road,
        ground: &mut impl FnMut(Xz) -> Option<i32>,
    ) -> Option<Vec<(Xz, i32)>> {
        let mut strip = Vec::with_capacity(self.length as usize * 3);
        let mut profile = Vec::<i32>::new();
        for d in 0..self.length {
            let mid = self.at(d);
            let y = ground(mid)?;
            // Permit single steps but not a sustained staircase.
            if profile.last().is_some_and(|prev| y.abs_diff(*prev) > 1)
                || (d >= 6 && y.abs_diff(profile[d as usize - 6]) > 2)
            {
                return None;
            }
            profile.push(y);
            for lane in -1..=1 {
                let p = offset(mid, FACING[(self.turn + 1) % 4], lane);
                if roads.contains_key(&p) || (lane != 0 && y.abs_diff(ground(p)?) > 1) {
                    return None;
                }
                if d == 0 && !roads.is_empty() {
                    let join = offset(p, FACING[self.turn], -1);
                    if y.abs_diff(*roads.get(&join)?) > 1 {
                        return None;
                    }
                }
                strip.push((p, y));
            }
        }
        Some(strip)
    }

    fn exit(self, roads: &Road, forward: bool) -> TownExit {
        let p = self.at(if forward { self.length - 1 } else { 0 });
        TownExit {
            at: point(p, roads[&p]),
            outward: FACING[if forward {
                self.turn
            } else {
                (self.turn + 2) % 4
            }],
        }
    }
}

struct Frontage {
    street: Xz,
    turn: usize,
}

impl Frontage {
    fn fit(
        self,
        usage: BuildingUse,
        roads: &Road,
        lots: &[TownLot],
        ground: &mut impl FnMut(Xz) -> Option<i32>,
    ) -> Option<TownLot> {
        let front = FACING[self.turn];
        let side = FACING[(self.turn + 1) % 4];
        let y = *roads.get(&self.street)?;
        let origin = offset(self.street, front, -7);
        // Exact template envelopes in templates.json: z=-5..6 including
        // overhangs. Include the full front canopy.
        let half = match usage {
            BuildingUse::Home | BuildingUse::Clinic => 5,
            BuildingUse::Grocer | BuildingUse::Warehouse => 6,
        };
        let a = offset(offset(origin, front, -5), side, -half);
        let b = offset(offset(origin, front, 6), side, half);
        let min = [a[0].min(b[0]), a[1].min(b[1])];
        let max = [a[0].max(b[0]), a[1].max(b[1])];
        if lots
            .iter()
            .any(|lot| (0..2).all(|i| min[i] <= lot.max[i] + 1 && max[i] + 1 >= lot.min[i]))
        {
            return None;
        }
        // A low total relief can still hide a cliff or hole. Check both
        // horizontal neighbors in a single pass over the rotated footprint.
        let mut previous = [y; 13];
        for x in min[0]..=max[0] {
            let mut last = None::<i32>;
            for z in min[1]..=max[1] {
                if roads.contains_key(&[x, z]) {
                    return None;
                }
                let h = ground([x, z])?;
                let i = (z - min[1]) as usize;
                if h.abs_diff(y) > 2
                    || (x > min[0] && h.abs_diff(previous[i]) > 1)
                    || last.is_some_and(|p| h.abs_diff(p) > 1)
                {
                    return None;
                }
                previous[i] = h;
                last = Some(h);
            }
        }
        Some(TownLot {
            usage,
            origin: point(origin, y),
            rotation: self.turn as u8,
            min,
            max,
            entrance: point(offset(origin, front, 4), y),
            street: point(self.street, y),
        })
    }
}

/// Pass a stable read-only snapshot of natural terrain and prior protection
/// (None for unavailable ground). Never feed back this plan's own exploration.
/// At most 9,846 calls: two 159x3 trunk attempts, six 78x3 branches and
/// 48 plots of at most 13x12. Reject failed strips/plots atomically. If no
/// through street, no side street or fewer than eight lots fit, skip the site.
pub(crate) fn plan_town(
    seed: u64,
    center: Xz,
    mut sample: impl FnMut(Xz) -> Option<TownSurface>,
) -> Option<TownLayout> {
    let (radius, mut rng) = site_draw(seed, center)?;
    let mut ground = |p: Xz| {
        if (0..2).any(|i| (p[i] - center[i]).abs() > radius) {
            return None;
        }
        let s = sample(p)?;
        (!s.water && !s.protected && (1..HEIGHT - 10).contains(&s.height)).then_some(s.height)
    };
    let mut roads = Road::new();
    let first = rng.below(4) as usize;
    let (trunk, strip) = [first, (first + 1) % 4].into_iter().find_map(|turn| {
        let street = Street {
            start: offset(center, FACING[turn], -radius),
            turn,
            length: 2 * radius + 1,
        };
        Some((street, street.grade(&roads, &mut ground)?))
    })?;
    roads.extend(strip);
    let mut exits = vec![trunk.exit(&roads, false), trunk.exit(&roads, true)];
    let mut streets = vec![trunk];
    // Three separated junction sockets per bank. Offset the two banks
    // independently so that T-junctions and four-way crossings can both occur.
    for turn in [(trunk.turn + 1) % 4, (trunk.turn + 3) % 4] {
        let mut sockets = [
            -18 - rng.below((radius - 32) as u64) as i32,
            rng.below(7) as i32 - 3,
            18 + rng.below((radius - 32) as u64) as i32,
        ];
        rng.shuffle(&mut sockets);
        let mut remaining = 1 + rng.below(2);
        for along in sockets {
            let junction = offset(center, FACING[trunk.turn], along);
            let branch = Street {
                start: offset(junction, FACING[turn], 2),
                turn,
                length: radius - 1,
            };
            if let Some(strip) = branch.grade(&roads, &mut ground) {
                roads.extend(strip);
                exits.push(branch.exit(&roads, true));
                streets.push(branch);
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
            }
        }
    }
    if streets.len() == 1 {
        return None;
    }
    let mut candidates = Vec::new();
    for street in streets {
        for turn in [(street.turn + 1) % 4, (street.turn + 3) % 4] {
            let mut d = 7 + rng.below(5) as i32;
            while d < street.length - 7 {
                candidates.push(Frontage {
                    street: offset(street.at(d), FACING[turn], -1),
                    turn,
                });
                d += 15 + rng.below(4) as i32;
            }
        }
    }
    rng.shuffle(&mut candidates);
    use BuildingUse::*;
    let target = 8 + rng.below(11) as usize;
    let mut lots = Vec::new();
    for candidate in candidates.into_iter().take(MAX_LOT_TRIES) {
        // Retry required uses on other frontages if a plot is unsuitable.
        let usage = match lots.len() {
            0 => Home,
            1 => Grocer,
            2 => Clinic,
            3 => Warehouse,
            _ => [Home, Home, Home, Home, Grocer, Warehouse][rng.below(6) as usize],
        };
        if let Some(lot) = candidate.fit(usage, &roads, &lots, &mut ground) {
            lots.push(lot);
            if lots.len() == target {
                break;
            }
        }
    }
    if lots.len() < 8 {
        return None;
    }
    Some(TownLayout {
        radius,
        roads: roads.into_iter().map(|(p, y)| point(p, y)).collect(),
        exits,
        lots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    fn flat(_: Xz) -> Option<TownSurface> {
        Some(TownSurface {
            height: 38,
            water: false,
            protected: false,
        })
    }

    #[test]
    fn column_lookup_matches_inclusive_reservations_on_both_sides_of_zero() {
        let planner =
            TownPlanner::new(12345, |_| panic!("geometry only"), |_| panic!("no terrain"));
        for region in [[-2, 1], [-1, -1], [0, 0], [1, -1], [12, 37]] {
            let site = planner.candidate(region).unwrap();
            assert_eq!(site.region, region);
            let [min, max] = site.bounds();
            let origin = region.map(|v| v * 192);
            for (c, start) in site.center.into_iter().zip(origin) {
                assert!(c - 79 >= start + 4);
                assert!(c + 79 < start + 192 - 4);
            }
            for x in 0..12 {
                for z in 0..12 {
                    let col = [region[0] * 12 + x, region[1] * 12 + z];
                    let overlaps =
                        (0..2).all(|i| col[i] * 16 + 15 >= min[i] && col[i] * 16 <= max[i]);
                    assert_eq!(planner.candidate_for_column(col), overlaps.then_some(site));
                }
            }
        }
        for bad in [i32::MIN, -171, 170, i32::MAX] {
            assert!(planner.candidate([bad, 0]).is_none());
            assert!(planner.layout([0, bad]).is_none());
        }
        for bad in [i32::MIN, -2049, 2048, i32::MAX] {
            assert!(planner.candidate_for_column([bad, bad]).is_none());
        }
    }

    #[test]
    fn cached_veto_includes_partial_columns_and_is_scoped_to_one_snapshot() {
        let region = [-1, 0];
        let open = TownPlanner::new(83, |_| true, flat);
        let site = open.candidate(region).unwrap();
        let old_column = site.bounds()[1].map(|v| v.div_euclid(16));
        let checks = Arc::new(AtomicUsize::new(0));
        let counter = checks.clone();
        let frozen = TownPlanner::new(
            83,
            move |candidate| {
                counter.fetch_add(1, Relaxed);
                let [min, max] = candidate.bounds();
                (0..2).any(|i| old_column[i] * 16 > max[i] || old_column[i] * 16 + 15 < min[i])
            },
            |_| panic!("must veto before sampling"),
        );
        for column in [site.center.map(|v| v.div_euclid(16)), old_column] {
            let candidate = frozen.candidate_for_column(column).unwrap();
            assert_eq!(candidate, site);
            assert!(frozen.layout(candidate.region).is_none());
        }
        assert_eq!(checks.load(Relaxed), 1);
        let layout = open.layout(region).unwrap();
        assert_eq!(layout.radius, site.radius);
        assert_eq!(
            Some(layout.as_ref()),
            plan_town(83, site.center, flat).as_ref()
        );
    }

    #[test]
    fn negative_and_positive_slots_evict_without_affecting_replanning_order() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let planner = TownPlanner::new(
            13,
            |_| true,
            move |p| {
                counter.fetch_add(1, Relaxed);
                Some(TownSurface {
                    water: p[0] < 0,
                    ..flat(p)?
                })
            },
        );
        assert_eq!(planner.slots.len(), 576);
        let wet = [-1, -1];
        let dry = [CACHE_SIDE - 1, -1];
        assert!(planner.layout(wet).is_none());
        let rejected = calls.load(Relaxed);
        assert!(rejected > 0);
        assert!(planner.layout(wet).is_none());
        assert_eq!(calls.load(Relaxed), rejected);
        let first = planner.layout(dry).unwrap();
        let accepted = calls.load(Relaxed);
        assert!(accepted > rejected);
        assert!(Arc::ptr_eq(&first, &planner.layout(dry).unwrap()));
        assert_eq!(calls.load(Relaxed), accepted);
        assert!(planner.layout(wet).is_none());
        assert_eq!(calls.load(Relaxed), accepted + rejected);
        let second = planner.layout(dry).unwrap();
        assert_eq!(first, second);
        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(calls.load(Relaxed), 2 * accepted);
    }

    #[test]
    fn preview_does_not_hold_slot_while_planning_or_block_authority() {
        use std::sync::mpsc;
        let (started, ready) = mpsc::channel();
        let (resume, paused) = mpsc::channel();
        let paused = Mutex::new(paused);
        let calls = AtomicUsize::new(0);
        let planner = TownPlanner::new(
            19,
            move |_| {
                if calls.fetch_add(1, Relaxed) == 0 {
                    started.send(()).unwrap();
                    paused
                        .lock()
                        .unwrap()
                        .recv_timeout(std::time::Duration::from_secs(5))
                        .unwrap();
                }
                true
            },
            flat,
        );
        std::thread::scope(|scope| {
            let preview = scope.spawn(|| planner.layout([0, 0]).unwrap());
            ready.recv().unwrap();
            assert!(planner.slots[0].try_lock().is_ok());
            let authority = planner.layout([0, 0]).unwrap();
            resume.send(()).unwrap();
            assert!(Arc::ptr_eq(&preview.join().unwrap(), &authority));
        });
    }

    fn validate(layout: &TownLayout, center: Xz) {
        assert!((97..=159).contains(&(2 * layout.radius + 1)));
        assert!((8..=18).contains(&layout.lots.len()));
        assert!((3..=6).contains(&layout.exits.len()));
        let inside = |p: Xz| (0..2).all(|i| (p[i] - center[i]).abs() <= layout.radius);
        let roads: Road = layout.roads.iter().map(|&[x, y, z]| ([x, z], y)).collect();
        assert_eq!(roads.len(), layout.roads.len());
        assert!(roads.keys().all(|&p| inside(p)));
        // Flood from the town center using only cardinal steps of at most one block.
        let mut reached = BTreeSet::new();
        let mut todo = vec![center];
        while let Some(p) = todo.pop() {
            if !reached.insert(p) {
                continue;
            }
            for dir in FACING {
                let q = offset(p, dir, 1);
                if let Some(&h) = roads.get(&q) {
                    assert!(roads[&p].abs_diff(h) <= 1);
                    todo.push(q);
                }
            }
        }
        assert_eq!(reached.len(), roads.len());
        for exit in &layout.exits {
            let [x, y, z] = exit.at;
            assert_eq!(roads[&[x, z]], y);
            assert!(FACING.contains(&exit.outward));
            assert!(!inside(offset([x, z], exit.outward, 1)));
            let [dx, dz] = exit.outward;
            for shift in -1..=1 {
                assert_eq!(roads[&offset([x, z], [-dz, dx], shift)], y);
            }
        }
        let mut templates = BTreeSet::new();
        for lot in &layout.lots {
            templates.insert(lot.usage.template());
            let [x, y, z] = lot.origin;
            let rotate = |mut p: Xz| {
                for _ in 0..lot.rotation {
                    p = [-p[1], p[0]];
                }
                [x + p[0], z + p[1]]
            };
            assert!(lot.rotation < 4);
            assert_eq!(lot.entrance, point(rotate([0, 4]), y));
            assert_eq!(lot.street, point(rotate([0, 7]), y));
            assert_eq!(roads[&rotate([0, 7])], y);
            let half = match lot.usage.template() {
                "cottage" | "clinic" => 5,
                "warehouse" | "grocer" => 6,
                _ => panic!("unknown template"),
            };
            for u in -half..=half {
                for v in -5..=6 {
                    let p = rotate([u, v]);
                    assert!(inside(p));
                    assert!((0..2).all(|i| (lot.min[i]..=lot.max[i]).contains(&p[i])));
                    assert!(reached.insert(p), "lot/road or lot/lot collision at {p:?}");
                }
            }
        }
        assert_eq!(templates.len(), 4);
    }

    #[test]
    fn seeded_layouts_are_reproducible_connected_and_disjoint() {
        let mut turns = BTreeSet::new();
        let mut plans = BTreeSet::new();
        for seed in 0..48 {
            let center = if seed % 2 == 0 {
                [-315, -401]
            } else {
                [333, 123]
            };
            let mut count = 0;
            let layout = plan_town(seed, center, |p| {
                count += 1;
                flat(p)
            })
            .unwrap();
            assert!(count <= 9846);
            assert_eq!(Some(&layout), plan_town(seed, center, flat).as_ref());
            validate(&layout, center);
            turns.extend(layout.lots.iter().map(|lot| lot.rotation));
            plans.insert((layout.radius, layout.exits.len(), layout.lots.len()));
        }
        assert_eq!(turns.len(), 4);
        assert!(plans.len() > 12);
    }

    #[test]
    fn grading_tracks_hills_locally() {
        let height = |[x, z]: Xz| 42 + x.div_euclid(21) + z.div_euclid(24);
        let layout = plan_town(42, [0, 0], |p| {
            Some(TownSurface {
                height: height(p),
                ..flat(p)?
            })
        })
        .unwrap();
        validate(&layout, [0, 0]);
        let mut levels = BTreeSet::new();
        for lot in &layout.lots {
            levels.insert(lot.origin[1]);
            for x in lot.min[0]..=lot.max[0] {
                for z in lot.min[1]..=lot.max[1] {
                    assert!(height([x, z]).abs_diff(lot.origin[1]) <= 2);
                }
            }
        }
        assert!(levels.len() > 1);
        assert!(layout
            .roads
            .iter()
            .all(|&[x, y, z]| height([x, z]).abs_diff(y) <= 1));
    }

    #[test]
    fn rejected_main_road_leaves_no_cells_and_alternate_axis_is_tried() {
        let center = [-94, 26];
        let before = plan_town(6, center, flat).unwrap();
        let end = before.exits[1];
        let [x, _, z] = end.at;
        let [dx, dz] = end.outward;
        let wet = [x - dz, z + dx]; // Last lateral cell, not the centerline.
        let after = plan_town(6, center, |p| {
            Some(TownSurface {
                water: p == wet,
                ..flat(p)?
            })
        })
        .unwrap();
        validate(&after, center);
        assert_ne!(after.exits[1].outward, end.outward);
        assert!(after.roads.iter().all(|&[x, _, z]| [x, z] != wet));
    }

    #[test]
    fn even_one_block_under_an_eave_can_veto_a_lot() {
        let before = plan_town(23, [0, 0], flat).unwrap();
        let blocked = before.lots[0].min;
        for (water, protected) in [(true, false), (false, true), (false, false)] {
            let after = plan_town(23, [0, 0], |p| {
                if p == blocked {
                    Some(TownSurface {
                        height: if water || protected { 38 } else { 40 },
                        water,
                        protected,
                    })
                } else {
                    flat(p)
                }
            })
            .unwrap();
            validate(&after, [0, 0]);
            assert!(after
                .lots
                .iter()
                .all(|lot| (0..2).any(|i| blocked[i] < lot.min[i] || blocked[i] > lot.max[i])));
        }
    }

    #[test]
    fn boundary_sample_coverage_includes_shoulders_roofs_and_porches() {
        let center = [-LIMIT + 79, LIMIT - 80];
        let mut visited = BTreeSet::new();
        let layout = plan_town(u64::MAX, center, |p| {
            assert!(p.iter().all(|v| (-LIMIT..LIMIT).contains(v)));
            visited.insert(p);
            flat(p)
        })
        .unwrap();
        validate(&layout, center);
        for [x, _, z] in layout.roads {
            assert!(visited.contains(&[x, z]));
        }
        for lot in layout.lots {
            for x in lot.min[0]..=lot.max[0] {
                for z in lot.min[1]..=lot.max[1] {
                    assert!(visited.contains(&[x, z]));
                }
            }
        }
    }

    #[test]
    fn invalid_sites_are_skipped_without_partial_results() {
        for n in [i32::MIN, -LIMIT, LIMIT - 1, i32::MAX] {
            assert!(plan_town(1, [0, n], |_| panic!("out of world")).is_none());
            assert!(plan_town(1, [n, 0], |_| panic!("out of world")).is_none());
        }
        for h in [i32::MIN, 0, HEIGHT - 10, i32::MAX] {
            assert!(plan_town(1, [0, 0], |p| Some(TownSurface {
                height: h,
                ..flat(p)?
            }))
            .is_none());
        }
        assert!(plan_town(1, [0, 0], |_| None).is_none());
        assert!(plan_town(1, [0, 0], |p| Some(TownSurface {
            water: true,
            ..flat(p)?
        }))
        .is_none());
        assert!(plan_town(1, [0, 0], |p| Some(TownSurface {
            protected: true,
            ..flat(p)?
        }))
        .is_none());
        assert!(plan_town(1, [0, 0], |[x, z]| Some(TownSurface {
            height: 40 + (x + z).rem_euclid(2) * 8,
            ..flat([x, z])?
        }))
        .is_none());
        // Every step alone is legal, but the continuous grade is too steep.
        assert!(plan_town(1, [0, 0], |[x, z]| Some(TownSurface {
            height: 54 + (x + z).div_euclid(2),
            ..flat([x, z])?
        }))
        .is_none());
        // Narrow dry cross admits through roads, but cannot supply eight lots.
        assert!(plan_town(1, [0, 0], |[x, z]| Some(TownSurface {
            water: x.abs() > 4 && z.abs() > 4,
            ..flat([x, z])?
        }))
        .is_none());
    }
}
