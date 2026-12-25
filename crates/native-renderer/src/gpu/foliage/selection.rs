//! Bound the GPU working set independently of the voxel cache.
use super::{Kind, BATCHES, PER_BATCH};
use exa_native_client::terrain::{Groups, Ticket};
use glam::Vec3;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

const RADIUS: f32 = 47.;
const LIMIT: usize = 16_384;
const UPLOADS: usize = 6;
const BUDGET: Duration = Duration::from_micros(750);

type Point = [f32; 3];
// The same terrain ticket can receive new anchors after an equipment edit.
type Key = (Ticket, u64, Kind);
pub(super) struct Resident {
    pub slot: u32,
    pub points: Vec<Point>,
}

#[derive(Default)]
pub(super) struct Selection {
    eye: Option<Vec3>,
    v4: bool,
    sources: Vec<(Ticket, u64)>,
    pub live: BTreeMap<Key, Resident>,
    pending: VecDeque<Key>,
    wanted: BTreeMap<Key, Vec<Point>>,
    pub capped: bool,
}

impl Selection {
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    pub fn select<'a>(
        &mut self,
        sources: impl Iterator<Item = (Ticket, u64, &'a Groups)> + Clone,
        eye: Vec3,
        v4: bool,
    ) {
        let eye = eye.round();
        if self.eye == Some(eye)
            && self.v4 == v4
            && sources
                .clone()
                .map(|(t, v, _)| (t, v))
                .eq(self.sources.iter().copied())
        {
            return;
        }
        self.eye = Some(eye);
        self.v4 = v4;
        self.sources.clear();
        let mut ranked = Vec::new();
        for (t, v, groups) in sources {
            self.sources.push((t, v));
            let Ticket::Near { origin, .. } = t else {
                continue;
            };
            let center = Vec3::from_array(origin.map(|x| x as f32)) + Vec3::splat(8.);
            let d = center.distance_squared(eye);
            if d <= (RADIUS + 14.).powi(2) {
                ranked.push((d, t, v, groups));
            }
        }
        // Prefer nearby batches when the global limit is reached. Ticket order breaks ties.
        ranked.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let mut wanted = BTreeMap::new();
        let mut count = 0;
        self.capped = false;
        let mut additions = Vec::new();
        for (_, ticket, version, groups) in ranked {
            for (name, source) in groups {
                let Some(kind) = Kind::parse(name) else {
                    continue;
                };
                let key = (ticket, version, kind);
                let points: Vec<_> = source
                    .iter()
                    .copied()
                    .filter(|p| Vec3::from(*p).distance_squared(eye) <= RADIUS * RADIUS)
                    .take(PER_BATCH)
                    .collect();
                if points.is_empty() {
                    continue;
                }
                if wanted.len() >= BATCHES || count + points.len() > LIMIT {
                    self.capped = true;
                    continue;
                }
                count += points.len();
                additions.push(key);
                wanted.insert(key, points);
            }
        }
        // Keep an old radial subset until replacement only when its ticket and
        // anchor revision survived. Reserve space for both selection sizes.
        self.live.retain(|k, b| {
            let Some(next) = wanted.get(k) else {
                return false;
            };
            if b.points == *next {
                return true;
            }
            let extra = b.points.len().saturating_sub(next.len());
            if v4 && count + extra <= LIMIT {
                count += extra;
                true
            } else {
                false
            }
        });
        let needs = |k: &Key| {
            wanted
                .get(k)
                .is_some_and(|next| self.live.get(k).is_none_or(|b| &b.points != next))
        };
        self.pending.retain(needs);
        let queued: BTreeSet<_> = self.pending.iter().copied().collect();
        self.pending.extend(
            additions
                .into_iter()
                .filter(|k| needs(k) && !queued.contains(k)),
        );
        self.wanted = wanted;
    }

    pub fn upload(&mut self, mut write: impl FnMut(Kind, u32, &[Point])) -> usize {
        if self.pending.is_empty() {
            return 0;
        }
        let start = Instant::now();
        let mut used = [false; BATCHES];
        for batch in self.live.values() {
            used[batch.slot as usize] = true;
        }
        let mut free = used
            .iter()
            .enumerate()
            .filter_map(|(slot, &busy)| (!busy).then_some(slot as u32));
        let mut uploads = 0;
        while uploads < UPLOADS && (uploads == 0 || start.elapsed() < BUDGET) {
            let Some(key) = self.pending.pop_front() else {
                break;
            };
            let slot = self
                .live
                .get(&key)
                .map(|b| b.slot)
                .unwrap_or_else(|| free.next().expect("Foliage batch limit exceeded"));
            let points = &self.wanted[&key];
            write(key.2, slot, points);
            self.live.insert(
                key,
                Resident {
                    slot,
                    points: points.clone(),
                },
            );
            uploads += 1;
        }
        uploads
    }
}
