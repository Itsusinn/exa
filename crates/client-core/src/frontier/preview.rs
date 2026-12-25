//! One on-foot gaze into a prepared public frame. No selection, permission,
//! request allocation or prediction of changes to the scene.

use super::{actor_bounds, CollisionBox, Feet, PreparedScene};
use exa_protocol::{
    valid_position,
    vehicle::{VehicleAction, VehicleRequest, VehicleTarget},
    PlayerInput, BLOCK_REACH,
};
use exa_simulation::{
    distance,
    equipment::ray_box,
    grid::Grid,
    overlaps_grid,
    targeting::resident::{Sight, CONTACT_EPS, LOCAL_LIMIT, REACH},
    vehicle::{
        interaction::{Intent, Placement},
        Neighborhood, LENGTH, WIDTH,
    },
    EYE_HEIGHT,
};

#[cfg(test)]
mod tests;

/// Look up the original row on this same scene via rows().vehicle(id) or
/// rows().resident(id). Never refresh a previously clicked revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Vehicle(VehicleTarget),
    Resident(u32),
}

pub struct Preview<'a> {
    scene: &'a PreparedScene,
    map: &'a Grid,
    feet: Feet,
    yaw: f32,
    pitch: f32,
}

impl PreparedScene {
    /// Supply the current near grid (including equipment), displayed or
    /// predicted feet and absolute view angles in radians. The caller owns
    /// frame coherence, life, mode and focus, including dismissal on blur.
    pub fn preview<'a>(
        &'a self,
        map: &'a Grid,
        feet: Feet,
        yaw: f32,
        pitch: f32,
    ) -> Option<Preview<'a>> {
        let view = PlayerInput {
            yaw,
            pitch,
            ..Default::default()
        };
        if self.driven_by(self.receiver).is_some()
            || !view.valid()
            || !valid_position(feet)
            || overlaps_grid(feet, map)
        {
            return None;
        }
        Some(Preview {
            scene: self,
            map,
            feet,
            yaw,
            pitch,
        })
    }
}

impl Preview<'_> {
    /// Only Inspect needs envelope fields for resolve_vehicle. Peek the
    /// current life generation and next vehicle request ID without consuming
    /// either. Neither is used for resident targeting. No packet escapes.
    pub fn target(&self, generation: u32, request_id: u64) -> Option<Target> {
        let target = self.nearest()?;
        match target {
            Target::Vehicle(key) => self.inspect(key, generation, request_id)?,
            Target::Resident(id) => self.resident(id)?,
        }
        Some(target)
    }

    /// Independent of the held item. frame_placement excludes the operator
    /// from the ray but tests their body against chassis and seat clearance.
    pub fn frame_placement(&self) -> Option<Placement> {
        Neighborhood {
            map: self.map,
            actors: &self.garage_actors(),
            vehicles: self.scene.vehicles.boxes(),
        }
        .frame_placement(self.feet, self.yaw, self.pitch)
        .ok()
    }

    // The first surface remains opaque even if its owner is unavailable.
    // Every skipped body still participates in the final occlusion query.
    fn nearest(&self) -> Option<Target> {
        let [x, y, z] = self.feet;
        let eye = [x, y + EYE_HEIGHT, z];
        let direction = [
            self.yaw.sin() * self.pitch.cos(),
            self.pitch.sin(),
            -self.yaw.cos() * self.pitch.cos(),
        ];
        let residents = self.scene.rows.residents().iter().filter_map(|row| {
            if distance(self.feet, row.position) > REACH + CONTACT_EPS {
                return None;
            }
            let (hit, _) = ray_box(eye, direction, actor_bounds(row.position))?;
            Some((hit, Target::Resident(row.id)))
        });
        let cars = self
            .scene
            .rows
            .vehicles()
            .iter()
            .zip(&self.scene.states)
            .filter_map(|(row, state)| {
                let hit = state.pose.ray_distance(self.feet, self.yaw, self.pitch)?;
                Some((hit, Target::Vehicle(row.target)))
            });
        let mut best = f32::INFINITY;
        let mut target = None;
        for (hit, candidate) in residents.chain(cars) {
            if hit < best {
                best = hit;
                target = Some(candidate);
            } else if hit == best {
                target = None;
            }
        }
        target
    }

    // The full diagonal, eye offset and snapped cell fit inside this margin
    // around the viewer, as in garage::neighbors. Test whole vehicle boxes.
    const RANGE: f32 = BLOCK_REACH + LENGTH + WIDTH + 3.;

    fn garage_actors(&self) -> Vec<Feet> {
        self.scene
            .walkers
            .iter()
            .chain(&self.scene.residents)
            .copied()
            .filter(|p| {
                [0, 2]
                    .into_iter()
                    .all(|i| (p[i] - self.feet[i]).abs() <= Self::RANGE)
            })
            .collect()
    }

    fn inspect(&self, key: VehicleTarget, generation: u32, request_id: u64) -> Option<()> {
        let (row, state) = self.scene.vehicle(key.id)?;
        if row.driver.is_some() || state.speed_mm_s() != 0 {
            return None;
        }
        let request = VehicleRequest {
            player_id: self.scene.receiver,
            generation,
            request_id,
            yaw: self.yaw,
            pitch: self.pitch,
            action: VehicleAction::Inspect { id: key.id },
        };
        // Exclude by ID, never by shape equality. A second car can reserve
        // exactly the same box in a geometrically inconsistent frame.
        let area = CollisionBox {
            min: self.feet.map(|v| v - Self::RANGE),
            max: self.feet.map(|v| v + Self::RANGE),
        };
        let vehicles: Vec<_> = self
            .scene
            .other_boxes(key.id)
            .filter(|b| area.overlaps(b))
            .collect();
        let mut actors = self.garage_actors();
        let near = Neighborhood {
            map: self.map,
            actors: &actors,
            vehicles: &vehicles,
        };
        if near
            .resolve_vehicle(self.feet, &request.interaction()?, Some((key, state.pose)))
            .ok()?
            != Intent::Inspect(key)
        {
            return None;
        }
        actors.push(self.feet);
        Neighborhood {
            map: self.map,
            actors: &actors,
            vehicles: &vehicles,
        }
        .check(state.pose, false)
        .ok()
    }

    fn resident(&self, id: u32) -> Option<()> {
        let at = self.scene.rows.resident(id)?.position;
        let body = actor_bounds(at);
        // Sight does not probe the floor. Reject missing or empty support
        // under any occupied cell. Patrol owns the exact indoor floor rules.
        let cells = |i: usize| body.min[i].floor() as i32..=body.max[i].floor() as i32;
        for x in cells(0) {
            for z in cells(2) {
                let below = [x, at[1].floor() as i32 - 1, z];
                if self.map.get(below) == 255 || !self.map.solid(below) {
                    return None;
                }
            }
        }
        // Match resident_local's margin on both eye and crosshair segments.
        // Only the receiver ID is retained. Other walking players block as
        // non-interacting actors, so a crowded neighborhood may fail early.
        const PAD: f32 = REACH + 0.1;
        let area = CollisionBox {
            min: body.min.map(|v| v - PAD),
            max: body.max.map(|v| v + PAD),
        };
        let peers = self
            .scene
            .rows
            .residents()
            .iter()
            .filter(|r| r.id != id)
            .map(|r| r.position);
        let others: Vec<_> = self
            .scene
            .walkers
            .iter()
            .copied()
            .chain(peers)
            .filter(|&p| area.overlaps(&actor_bounds(p)))
            .take(LOCAL_LIMIT + 1)
            .collect();
        let vehicles: Vec<_> = self
            .scene
            .vehicles
            .boxes()
            .iter()
            .copied()
            .filter(|b| area.overlaps(b))
            .take(LOCAL_LIMIT + 1)
            .collect();
        if others.iter().any(|&p| body.overlaps(&actor_bounds(p)))
            || vehicles.iter().any(|b| body.overlaps(b))
        {
            return None;
        }
        let viewer = self.scene.receiver;
        let players = [(viewer, self.feet)];
        // An extra entry forces Sight::new to reject an overflowing slice.
        let sight = Sight::new(self.map, at, &players, &others, &vehicles)?;
        if !sight.visible(viewer) {
            return None;
        }
        sight.target_distance(viewer, self.yaw, self.pitch)?;
        Some(())
    }
}
