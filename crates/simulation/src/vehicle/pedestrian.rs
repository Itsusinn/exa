//! Static vehicle occupancy for one local character step or visibility query.
//! Refresh after a pose or seat change. The caller selects every vehicle whose
//! footprint can reach the sweep or segment, including across column boundaries.
//! Exclude the moving character and all represented drivers from the actor list.

use super::{actor_bounds, equipment, in_world, Blocked, CollisionBox, VehiclePose};
use exa_model::{player::Body, valid_position};

#[cfg(test)]
mod tests;

// Both the player and entity archives allow vertical speeds up to 100 m/s.
pub(crate) const MAX_RISE_SPEED: f32 = 100.;

/// Pre-gravity vertical reach for actor and frontier broad phases. The other
/// movement modes already fit their usual fixed margins.
pub fn rise_bound(body: &Body) -> f32 {
    let speed = body.velocity[1];
    if (0.0..=MAX_RISE_SPEED).contains(&speed) {
        speed * crate::DT
    } else {
        0.
    }
}

pub(crate) fn equipment_bounds(body: &Body) -> CollisionBox {
    let [x, y, z] = body.position;
    CollisionBox {
        min: [x - 3., y - 3., z - 3.],
        max: [x + 3., y + crate::HEIGHT + 3., z + 3.],
    }
}

/// Query the complete local vehicle and resident indices before each step or
/// replay. The usual 3 m margin covers flight, jumps, road lifts and falls.
/// Restored upward motion can travel farther. Bound it before gravity, without
/// changing the original equipment query or enlarging the horizontal search.
pub fn sweep_bounds(body: &Body) -> CollisionBox {
    let mut area = equipment_bounds(body);
    let rise = rise_bound(body);
    area.max[1] = body.position[1] + crate::HEIGHT + rise.max(3.);
    area
}

/// Protected occupants have the same full-height reservation on authority
/// and replay. Residents still participate in the ordinary actor sweep.
#[derive(Clone, Copy)]
pub struct FrontierObstacles<'a> {
    pub vehicles: &'a VehicleObstacles,
    pub residents: &'a [[f32; 3]],
}

impl FrontierObstacles<'_> {
    /// Only positive volume counts. Unlike placement, motion must still be
    /// able to publish an out-of-world position for the existing death rule.
    pub(crate) fn intersects(&self, feet: [f32; 3]) -> bool {
        let body = actor_bounds(feet);
        self.vehicles.boxes().iter().any(|b| b.overlaps(&body))
            || self
                .residents
                .iter()
                .any(|&p| actor_bounds(p).overlaps(&body))
    }
}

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
