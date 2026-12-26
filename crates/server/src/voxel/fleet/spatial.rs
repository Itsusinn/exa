//! Derived column membership only. The B2a rider is centred within the
//! horizontal footprint of the body. Keep both boxes for vertical tests.
use super::{CollisionBox, Fleet, Vehicle, VehicleId, VehiclePose};
use exa_protocol::{column_at, CHUNK_EDGE, WORLD_LIMIT};
use std::collections::HashMap;

type Column = [i32; 2];

fn rectangle([x0, z0]: Column, [x1, z1]: Column) -> impl Iterator<Item = Column> {
    (x0..=x1).flat_map(move |x| (z0..=z1).map(move |z| [x, z]))
}

// Positive volume only. A max face exactly on a seam occupies the lower
// column, even for negative multiples of CHUNK_EDGE.
fn footprint(pose: VehiclePose) -> (Column, Column) {
    let b = pose.bounds();
    (
        column_at(b.min),
        [0, 2].map(|i| (b.max[i].ceil() as i32 - 1).div_euclid(CHUNK_EDGE)),
    )
}

fn columns(pose: VehiclePose) -> impl Iterator<Item = Column> {
    let (first, last) = footprint(pose);
    rectangle(first, last)
}

#[derive(Default)]
pub(super) struct Spatial(HashMap<Column, Vec<VehicleId>>);

impl Spatial {
    pub(super) fn insert(&mut self, id: VehicleId, pose: VehiclePose) {
        for key in columns(pose) {
            self.0.entry(key).or_default().push(id);
        }
    }

    pub(super) fn remove(&mut self, id: VehicleId, pose: VehiclePose) {
        for key in columns(pose) {
            let bucket = self.0.get_mut(&key).expect("indexed vehicle");
            bucket.retain(|&other| other != id);
            if bucket.is_empty() {
                self.0.remove(&key);
            }
        }
    }

    pub(super) fn update(&mut self, id: VehicleId, old: VehiclePose, new: VehiclePose) {
        if old != new && footprint(old) != footprint(new) {
            self.remove(id, old);
            self.insert(id, new);
        }
    }
}

impl Fleet {
    /// No allocation, sorting or full scan on commit. Repeating a test
    /// across at most four shared columns is harmless for a boolean veto.
    pub(super) fn conflicts(
        &self,
        pose: VehiclePose,
        occupied: bool,
        except: Option<VehicleId>,
    ) -> bool {
        let mut boxes = pose.occupancy(occupied);
        let body = boxes.next().expect("vehicle body");
        let rider = boxes.next();
        columns(pose)
            .filter_map(|key| self.spatial.0.get(&key))
            .flatten()
            .filter(|&&id| Some(id) != except)
            .flat_map(|id| self.records[id].occupancy())
            .any(|other| body.overlaps(&other) || rider.is_some_and(|b| b.overlaps(&other)))
    }

    /// Unique, stable ID order even for repeated keys and multi-column bodies.
    pub fn in_columns(
        &self,
        keys: impl IntoIterator<Item = Column>,
    ) -> impl Iterator<Item = &Vehicle> {
        let mut ids = Vec::new();
        for key in keys {
            if let Some(bucket) = self.spatial.0.get(&key) {
                ids.extend_from_slice(bucket);
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter().map(move |id| &self.records[&id])
    }

    /// Closed query for local sweeps, rays and point tests. Include touching
    /// faces on both sides of a seam. For physical penetration use overlaps().
    pub fn nearby(&self, area: CollisionBox) -> impl Iterator<Item = &Vehicle> {
        let valid = (0..3).all(|i| {
            area.min[i].is_finite() && area.max[i].is_finite() && area.min[i] <= area.max[i]
        });
        const LIMIT: i32 = WORLD_LIMIT / CHUNK_EDGE;
        let first = [0, 2].map(|i| {
            (area.min[i].ceil() as i32)
                .saturating_sub(1)
                .div_euclid(CHUNK_EDGE)
                .max(-LIMIT)
        });
        let last = column_at(area.max).map(|n| n.min(LIMIT - 1));
        // A world-sized query can cover millions of empty columns. The
        // primary map already has the unique ID order of in_columns().
        let intersects = valid && first[0] <= last[0] && first[1] <= last[1];
        let scan = intersects && {
            let [x, z] = [0, 1].map(|i| (last[i] - first[i] + 1) as usize);
            x * z > self.records.len()
        };
        let all = scan.then(|| self.all());
        let indexed = (intersects && !scan).then(|| self.in_columns(rectangle(first, last)));
        all.into_iter()
            .flatten()
            .chain(indexed.into_iter().flatten())
            .filter(move |v| {
                v.occupancy()
                    .any(|b| (0..3).all(|i| area.min[i] <= b.max[i] && area.max[i] >= b.min[i]))
            })
    }

    /// Pass the whole potential sweep, including turns and vertical clearance.
    /// Emit both boxes of every candidate for B2a/B2b, excluding the mover.
    pub fn obstacles(
        &self,
        area: CollisionBox,
        except: Option<VehicleId>,
    ) -> impl Iterator<Item = CollisionBox> + '_ {
        self.nearby(area)
            .filter(move |v| Some(v.id) != except)
            .flat_map(Vehicle::occupancy)
    }
}
