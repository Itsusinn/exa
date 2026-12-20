//! Static vehicle occupancy for one local character step or visibility query.
//! Refresh after a pose or seat change. The caller selects every vehicle whose
//! footprint can reach the sweep or segment, including across column boundaries.
//! Exclude the moving character and all represented drivers from the actor list.

use super::{actor_bounds, equipment, in_world, Blocked, CollisionBox, VehiclePose};
use exa_protocol::valid_position;

#[cfg(test)]
mod tests;

/// A read-only snapshot. Only vehicle poses can introduce shapes into the
/// character controller. An empty snapshot needs no allocation.
#[derive(Debug, Default)]
pub struct VehicleObstacles {
    boxes: Vec<CollisionBox>,
}

impl VehicleObstacles {
    /// Each flag denotes a seated driver. Pose construction bounds the chassis,
    /// but the driver's head can still exceed the world ceiling. Reject the
    /// whole snapshot in that case. Terrain support is checked by the owner.
    pub fn new(vehicles: impl IntoIterator<Item = (VehiclePose, bool)>) -> Result<Self, Blocked> {
        let mut boxes = Vec::new();
        for (pose, occupied) in vehicles {
            for shape in pose.occupancy(occupied) {
                if (0..3).any(|i| {
                    !shape.min[i].is_finite()
                        || !shape.max[i].is_finite()
                        || shape.min[i] >= shape.max[i]
                }) {
                    return Err(Blocked::InvalidPose);
                }
                in_world(shape)?;
                boxes.push(shape);
            }
        }
        // Keep Rapier insertion order independent of spatial index traversal.
        // A vehicle straddling multiple columns may be returned more than once.
        boxes.sort_unstable_by(|a, b| {
            for i in 0..3 {
                let order = a.min[i]
                    .total_cmp(&b.min[i])
                    .then_with(|| a.max[i].total_cmp(&b.max[i]));
                if !order.is_eq() {
                    return order;
                }
            }
            std::cmp::Ordering::Equal
        });
        boxes.dedup();
        Ok(Self { boxes })
    }

    /// Also suitable for Neighborhood::vehicles after excluding the subject.
    pub fn boxes(&self) -> &[CollisionBox] {
        &self.boxes
    }

    /// Test the full actor reservation used by vehicle movement. Touching a
    /// face (e.g. standing on the roof) is allowed. Invalid bodies fail closed.
    /// Check before spawning or teleporting; stepping does not resolve an
    /// already intersecting start or move the actor with a departing vehicle.
    pub fn overlaps_actor(&self, feet: [f32; 3]) -> bool {
        let body = actor_bounds(feet);
        !valid_position(feet)
            || in_world(body).is_err()
            || self.boxes.iter().any(|shape| shape.overlaps(&body))
    }

    /// Combine with clear_line_grid. Like its equipment test, count contact
    /// at the start but allow a hit confined to the last 0.1 mm at the target.
    /// Invalid endpoints block, a valid zero-length segment is clear. Uses the
    /// conservative occupancy, not the oriented crosshair selection surface.
    pub fn blocks_line(&self, from: [f32; 3], to: [f32; 3]) -> bool {
        if !valid_position(from) || !valid_position(to) {
            return true;
        }
        let length = crate::distance(from, to);
        if length <= 1e-4 {
            return false;
        }
        let direction = std::array::from_fn(|i| (to[i] - from[i]) / length);
        self.boxes.iter().any(|&shape| {
            equipment::ray_box(from, direction, shape)
                .is_some_and(|(distance, _)| distance < length - 1e-4)
        })
    }
}
