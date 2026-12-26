//! Bounded, snapshot-local cache of accepted and rejected town reservations.

use super::{plan_town, TownCandidate, TownLayout, TownSurface, Xz};
use std::sync::{Arc, Mutex};

// A contiguous 24x24 region window (4608 blocks per axis) has no collisions.
const CACHE_SIDE: i32 = 24;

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
        TownCandidate::locate(self.seed, region)
    }

    /// Accept column indices, not block origins.
    pub fn candidate_for_column(&self, column: Xz) -> Option<TownCandidate> {
        TownCandidate::for_column(self.seed, column)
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

#[cfg(test)]
mod tests {
    use super::super::tests::flat;
    use super::*;
    use exa_model::CHUNK_EDGE;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    #[test]
    fn cached_veto_includes_partial_columns_and_is_scoped_to_one_snapshot() {
        let region = [-1, 0];
        let open = TownPlanner::new(83, |_| true, flat);
        let site = open.candidate(region).unwrap();
        let old_column = site.bounds()[1].map(|v| v.div_euclid(CHUNK_EDGE));
        let checks = Arc::new(AtomicUsize::new(0));
        let counter = checks.clone();
        let frozen = TownPlanner::new(
            83,
            move |candidate| {
                counter.fetch_add(1, Relaxed);
                let [min, max] = candidate.bounds();
                (0..2).any(|i| {
                    let start = old_column[i] * CHUNK_EDGE;
                    start > max[i] || start + CHUNK_EDGE <= min[i]
                })
            },
            |_| panic!("must veto before sampling"),
        );
        for column in [site.center.map(|v| v.div_euclid(CHUNK_EDGE)), old_column] {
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
}
