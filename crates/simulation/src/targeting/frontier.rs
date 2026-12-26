//! Additional local occlusion for ordinary world interactions. The caller
//! supplies a complete snapshot for every tested segment (including all
//! container parts and candidate ports), excluding the viewer and the subject.
//! Vehicle maintenance and resident conversations retain their own rules.

use super::{resident::actor_bounds, BlockHit};
use crate::{
    distance,
    equipment::{self, ray_box, CollisionBox, WorldHit},
    grid::Grid,
};
use exa_model::{valid_position, WORLD_HEIGHT, WORLD_LIMIT};

#[cfg(test)]
mod tests;

type Point = [f32; 3];

/// One read-only interaction ray. Actor tests never modify the underlying edit surface.
pub struct Aim {
    /// Original static ray for tools that apply their own preview rules.
    pub static_surface: Option<WorldHit>,
    pub surface: Option<WorldHit>,
    pub gather: Option<([i32; 3], u8)>,
    eye: Point,
    direction: Point,
    limit: f32,
}

impl Aim {
    /// First contact in metres. Terrain, unknown cells and other solid obstacles win ties.
    pub fn actor_distance(&self, feet: Point) -> Option<f32> {
        if !valid_position(feet) {
            return None;
        }
        let (t, _) = ray_box(self.eye, self.direction, actor_bounds(feet))?;
        (t <= exa_model::BLOCK_REACH && t < self.limit).then_some(t)
    }
}

/// Borrow current vehicle occupancy and resident feet. No sorting, truncation
/// or allocation for dynamic tests. Default is for callers with no blockers.
#[derive(Clone, Copy, Default)]
pub struct Obstacles<'a> {
    vehicles: &'a [CollisionBox],
    residents: &'a [Point],
}

impl<'a> Obstacles<'a> {
    /// Pass VehicleObstacles::boxes() or complete VehiclePose::occupancy
    /// results, including occupied seats. Do not add players or zombies to
    /// residents. A malformed snapshot must invalidate the whole query.
    pub fn new(vehicles: &'a [CollisionBox], residents: &'a [Point]) -> Option<Self> {
        let view = Self {
            vehicles,
            residents,
        };
        let limit = WORLD_LIMIT as f32;
        let valid = view.shapes().all(|b| {
            (0..3).all(|i| b.min[i] < b.max[i])
                && b.min[1] >= 0.
                && b.max[1] <= WORLD_HEIGHT as f32
                && [0, 2]
                    .into_iter()
                    .all(|i| b.min[i] >= -limit && b.max[i] <= limit)
        });
        valid.then_some(view)
    }

    pub(crate) fn is_empty(self) -> bool {
        self.vehicles.is_empty() && self.residents.is_empty()
    }

    fn shapes(self) -> impl Iterator<Item = CollisionBox> + 'a {
        self.vehicles
            .iter()
            .copied()
            .chain(self.residents.iter().copied().map(actor_bounds))
    }

    /// Dynamic part only. Combine with clear_line_grid for melee, sight or
    /// pickup. Match VehicleObstacles::blocks_line including start contact,
    /// the open final 0.1 mm, and invalid endpoints.
    pub fn blocks_line(self, from: Point, to: Point) -> bool {
        if !valid_position(from) || !valid_position(to) {
            return true;
        }
        if self.is_empty() {
            return false;
        }
        let length = distance(from, to);
        if length <= 1e-4 {
            return false;
        }
        let direction = std::array::from_fn(|i| (to[i] - from[i]) / length);
        self.shapes()
            .any(|shape| ray_box(from, direction, shape).is_some_and(|(t, _)| t < length - 1e-4))
    }

    pub(crate) fn blocks_target(
        self,
        map: &Grid,
        eye: Point,
        direction: Point,
        hit: &WorldHit,
    ) -> bool {
        if self.is_empty() {
            return false;
        }
        let limit = Self::entry(map, eye, direction, hit);
        self.shapes()
            .any(|shape| ray_box(eye, direction, shape).is_some_and(|(t, _)| t <= limit))
    }

    fn entry(map: &Grid, eye: Point, direction: Point, hit: &WorldHit) -> f32 {
        // Full cells use accumulated DDA steps. Compare their entry plane
        // with the same single division as ray_box so equal faces tie even
        // on oblique rays. Parts and devices already report ray_box distance.
        let mut limit = hit.distance;
        if hit.equipment.is_none()
            && exa_model::furniture::block_parts(map.get(hit.position)).is_none()
        {
            if let Some(i) = hit.normal.iter().position(|&n| n != 0) {
                let plane = hit.position[i] + i32::from(hit.normal[i] > 0);
                limit = (plane as f32 - eye[i]) / direction[i];
            }
        }
        limit
    }

    /// Resolve the edit surface, gathering (including water) and actor visibility together.
    pub fn aim(self, map: &Grid, feet: Point, yaw: f32, pitch: f32) -> Option<Aim> {
        let mut water = None;
        let equipment::Ray {
            eye,
            direction,
            surface,
        } = equipment::trace(map, feet, yaw, pitch, |hit| {
            water.get_or_insert(hit);
            false
        })?;
        let obstacle = self
            .shapes()
            .filter_map(|shape| ray_box(eye, direction, shape).map(|(t, _)| t))
            .fold(f32::INFINITY, f32::min);
        let entry = |hit: &WorldHit| Self::entry(map, eye, direction, hit);
        let solid = surface.as_ref().map_or(f32::INFINITY, entry);
        let limit = obstacle.min(solid);
        let static_surface = surface.filter(|hit| hit.known(map));
        let surface = static_surface.filter(|_| solid < obstacle);
        let gather = water
            .filter(|hit| entry(hit) < obstacle)
            .or(surface)
            .and_then(|hit| equipment::gather_hit(map, hit));
        Some(Aim {
            static_surface,
            surface,
            gather,
            eye,
            direction,
            limit,
        })
    }

    /// First static surface, unless a dynamic box is nearer or tied. Water
    /// remains transparent. Keep the original face, distance and device ID.
    pub fn target(self, map: &Grid, feet: Point, yaw: f32, pitch: f32) -> Option<WorldHit> {
        equipment::ray_target(map, feet, yaw, pitch, false, self)
    }

    pub fn target_block(self, map: &Grid, feet: Point, yaw: f32, pitch: f32) -> Option<BlockHit> {
        let hit = self.target(map, feet, yaw, pitch)?;
        hit.equipment.is_none().then_some(BlockHit {
            position: hit.position,
            normal: hit.normal,
        })
    }

    /// The gather ray stops at water and keeps the three-metre surface limit.
    pub fn gather_target(
        self,
        map: &Grid,
        feet: Point,
        yaw: f32,
        pitch: f32,
    ) -> Option<([i32; 3], u8)> {
        let hit = equipment::ray_target(map, feet, yaw, pitch, true, self)?;
        equipment::gather_hit(map, hit)
    }

    /// Direct commands and continued access do not require aiming again.
    pub fn container_reachable(self, map: &Grid, feet: Point, target: [i32; 3]) -> bool {
        crate::container_visible(map, feet, target, self)
    }

    /// Opening by crosshair additionally requires a visible first surface.
    pub fn targeted_container(
        self,
        map: &Grid,
        feet: Point,
        yaw: f32,
        pitch: f32,
    ) -> Option<[i32; 3]> {
        let hit = self.target_block(map, feet, yaw, pitch)?;
        self.container_reachable(map, feet, hit.position)
            .then_some(hit.position)
    }
}
