use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use RoadSurface::*;

const WORLD: RoadBounds = RoadBounds {
    limit: WORLD_LIMIT,
    height: exa_model::WORLD_HEIGHT,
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
    resume(&mut job).unwrap()
}

fn resume(job: &mut RoadJob<'_>) -> Result<Arc<RoadPatch>, NetworkError> {
    for _ in 0..256 {
        match job.poll() {
            Err(NetworkError::Yield) => (),
            result => return result,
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
                assert!(patch.in_column([x + REGION / CHUNK_EDGE, z]).is_none());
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
        finish(n.column([120 + i * (REGION / CHUNK_EDGE), 0]).unwrap());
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
        Some(
            if [x.div_euclid(CHUNK_EDGE), z.div_euclid(CHUNK_EDGE)] == [0, 0] {
                Blocked
            } else {
                Land(25)
            },
        )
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

#[test]
fn interrupted_discovery_retries_only_the_missing_bucket() {
    struct Empty(Arc<Mutex<Vec<Xz>>>);
    impl RoadSnapshot for Empty {
        fn sites(&self, key: Xz) -> Option<Vec<RoadSite>> {
            let mut calls = self.0.lock().unwrap();
            calls.push(key);
            (calls.len() != 29).then(Vec::new)
        }
        fn surface(&self, _: Xz) -> Option<RoadSurface> {
            unreachable!()
        }
    }
    let calls = Arc::new(Mutex::new(Vec::new()));
    let n = RoadNetwork::new(0, RoadRules::Legacy, WORLD, Empty(calls.clone())).unwrap();
    let column = [-1, -1];
    let mut job = n.column(column).unwrap();
    assert!(matches!(job.poll(), Err(NetworkError::Yield)));
    assert_eq!(calls.lock().unwrap().len(), 24);
    assert!(matches!(job.poll(), Err(NetworkError::Unavailable)));
    assert_eq!(n.occupancy(), [28, 0, 0]);
    let patch = job.poll().unwrap();
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 50);
    assert_eq!(calls[28], calls[29]);
    assert_eq!(n.occupancy(), [49, 0, 1]);
    let first = [-REGION / CHUNK_EDGE; 2];
    assert_eq!(column_region(first), [-1, -1]);
    assert!(patch.in_column(first).unwrap().is_empty());
    assert!(Arc::ptr_eq(&patch, &n.cached(first).unwrap()));
    assert!(patch.in_column([first[0] - 1, first[1]]).is_none());
    assert!(n.cached([first[0] - 1, first[1]]).is_none());
}

#[test]
fn fallback_survives_yield_eviction_and_unavailable_input() {
    let [a, b] = [[-130, 0], [120, 0]];
    let missing = Arc::new(AtomicBool::new(true));
    let flag = missing.clone();
    let n = network(
        7,
        vec![site(a, 24, &[EAST, [0, 1]]), site(b, 24, &[WEST])],
        move |p| match p {
            [-106, 0] => Some(Blocked),
            [-130, 24] if flag.load(Relaxed) => None,
            _ => Some(Land(25)),
        },
    );
    let mut job = n.pair(a, b).unwrap();
    for _ in 0..8 {
        assert!(matches!(job.poll(), Err(NetworkError::Yield)));
        if n.attempts.occupancy() == 1 {
            break;
        }
    }
    // The first gate failed. Retrying it after eviction would spend the only
    // search available and yield instead of reaching the missing second gate.
    assert_eq!(n.attempts.occupancy(), 1);
    *n.attempts.0.lock().unwrap() = Default::default();
    assert!(matches!(job.poll(), Err(NetworkError::Unavailable)));
    assert_eq!(n.attempts.occupancy(), 0);
    missing.store(false, Relaxed);
    let patch = job.poll().unwrap();
    assert_eq!(
        patch.roads[&[a, b]].centerline[0].center.pos,
        [-130, 25, 24]
    );
    assert!(patch.in_column([0, 0]).is_none());
    assert!(n.cached([0, 0]).is_none());
}

#[test]
fn interrupted_competitor_still_vetoes_the_shared_bridge() {
    let [a, b, c] = [[0, 0], [50, 0], [115, 0]];
    let missing = Arc::new(AtomicBool::new(true));
    let flag = missing.clone();
    let n = network(
        11,
        vec![
            site(a, 3, &[EAST]),
            site(b, 3, &[WEST]),
            site(c, 3, &[WEST]),
        ],
        move |[x, z]| {
            if [x, z] == [47, 0] && flag.load(Relaxed) {
                return None;
            }
            Some(if x < 25 && z.abs() > 1 {
                Blocked
            } else if (10..16).contains(&x) {
                Water(24)
            } else {
                Land(25)
            })
        },
    );
    let mut job = n.pair(c, a).unwrap();
    assert!(matches!(resume(&mut job), Err(NetworkError::Unavailable)));
    assert_eq!(n.attempts.occupancy(), 1);
    // The lower-priority raw route is ready. Only its competitor is missing.
    let attempts = n.attempts.0.lock().unwrap();
    let (&(pair, _), route) = attempts.0.first_key_value().unwrap();
    assert_eq!(pair, [a, c]);
    assert!(route.as_ref().unwrap().footprint().iter().any(|t| t.bridge));
    drop(attempts);
    assert!(matches!(job.poll(), Err(NetworkError::Unavailable)));
    missing.store(false, Relaxed);
    assert!(job.poll().unwrap().roads.is_empty());
    assert_eq!(n.attempts.occupancy(), 2);
    let patch = finish(n.column([0, 0]).unwrap());
    assert!(patch.roads.contains_key(&[a, b]));
    assert!(!patch.roads.contains_key(&[a, c]));
}

#[test]
fn a_region_is_published_only_after_all_edges_settle() {
    let [a, b, c] = [[10, 30], [50, 30], [120, 30]];
    let mut middle = site(b, 4, &[EAST, WEST]);
    for gate in &mut middle.exits {
        gate.at[1] = 26;
    }
    let sites = vec![site(a, 4, &[EAST]), middle, site(c, 4, &[WEST])];
    let expected = finish(
        network(3, sites.clone(), |_| Some(Land(25)))
            .column([0, 0])
            .unwrap(),
    );
    let missing = Arc::new(AtomicBool::new(true));
    let flag = missing.clone();
    let n = network(3, sites, move |p| {
        (p != [116, 30] || !flag.load(Relaxed)).then_some(Land(25))
    });
    let mut job = n.column([0, 0]).unwrap();
    assert!(matches!(resume(&mut job), Err(NetworkError::Unavailable)));
    assert_eq!(n.attempts.occupancy(), 1);
    assert!(n.cached([0, 1]).is_none());
    assert!(n.cached([7, 1]).is_none());
    missing.store(false, Relaxed);
    let patch = resume(&mut job).unwrap();
    assert!(patch.roads.contains_key(&[a, b]));
    assert!(patch.roads.contains_key(&[b, c]));
    assert!(!patch.steps.is_empty());
    assert_eq!(patch.roads, expected.roads);
    assert_eq!(patch.steps, expected.steps);
    assert_eq!(patch.columns, expected.columns);
    assert!(Arc::ptr_eq(&patch, &job.poll().unwrap()));
    assert!(Arc::ptr_eq(&patch, &n.cached([7, 1]).unwrap()));
}

#[test]
fn warm_cache_still_yields_before_publishing_after_32_steps() {
    // Three separate groups nominate 3, 3 and 1 edges. Only adjacent groups
    // enter one another's comparison windows. All seven routes touch the
    // region, including the shoulders along its northern edge.
    let mut sites = Vec::new();
    for z in [-1, 60] {
        sites.push(site([30, z], 3, &[EAST]));
        sites.push(site([50, z], 3, &[WEST, EAST]));
        sites.push(site([70, z], 3, &[WEST]));
    }
    sites.push(site([30, 120], 3, &[EAST]));
    sites.push(site([50, 120], 3, &[WEST]));
    let n = network(7, sites, |_| Some(Land(25)));
    let expected = finish(n.column([0, 0]).unwrap());
    assert_eq!(expected.roads.len(), 7);
    *n.patches.0.lock().unwrap() = Default::default();

    // 7 raw routes + 18 comparisons + 7 acceptances use the full poll.
    let mut job = n.column([1, 0]).unwrap();
    assert!(matches!(job.poll(), Err(NetworkError::Yield)));
    assert!(n.cached([0, 0]).is_none());
    let patch = job.poll().unwrap();
    assert_eq!(patch.columns, expected.columns);
    assert!(Arc::ptr_eq(&patch, &n.cached([0, 0]).unwrap()));
}
