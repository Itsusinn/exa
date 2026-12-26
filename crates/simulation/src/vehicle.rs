//! Local geometry queries for a single-seat utility vehicle. All dimensions are
//! metres. Local +X is right, +Y up, -Z forward. The caller owns assembly,
//! identity, control, integration and the spatial index of dynamic obstacles.
use crate::{
    actor_bounds,
    equipment::{self, CollisionBox},
    grid::Grid,
    targeting::ViewRay,
};
use exa_model::{vehicle::VehicleSlot, BLOCK_REACH, WORLD_HEIGHT, WORLD_LIMIT};
use std::f32::consts::TAU;

pub mod cargo;
pub mod drive;
mod ground;
pub mod interaction;
pub mod pedestrian;
mod query;
pub mod service;
#[cfg(test)]
mod tests;

pub const WIDTH: f32 = 1.4;
pub const LENGTH: f32 = 2.2;
/// Broad-phase margin for both the rotated chassis and a seated driver.
/// Deliberately larger than the half-diagonal to cover rounding at seams.
pub const OCCUPANCY_MARGIN: f32 = WIDTH + LENGTH;
pub const BODY_HEIGHT: f32 = 1.25;
pub const WHEEL_RADIUS: f32 = 0.25;
pub const DRIVER_FLOOR: f32 = 0.30;
/// Upper bounds per geometric trial, independent of speed and tick rate.
pub const MAX_STEP_DISTANCE: f32 = 0.25;
pub const MAX_STEP_TURN: f32 = 0.2;

/// Local axle centres and component base centres, including unfilled slots.
pub const fn mount(slot: VehicleSlot) -> [f32; 3] {
    match slot {
        VehicleSlot::FrontAxle => [0., WHEEL_RADIUS, -0.76],
        VehicleSlot::RearAxle => [0., WHEEL_RADIUS, 0.76],
        VehicleSlot::Seat => [0., DRIVER_FLOOR, 0.],
        VehicleSlot::Engine => [0., DRIVER_FLOOR, -0.74],
        VehicleSlot::CargoBox => [0., DRIVER_FLOOR, 0.74],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    InvalidPose,
    OutsideWorld,
    Unknown,
    Water,
    Unsupported,
    Riser,
    Terrain,
    Equipment,
    Actor,
    Vehicle,
    StepTooLarge,
    NoExit,
}

/// Geometrically valid pose. The centre of the ground plane sits on the
/// highest contacted tread. Call Neighborhood::check to verify actual support.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehiclePose {
    position: [f32; 3],
    yaw: f32,
}

/// Search from the operator for placement or from the vehicle for motion
/// and exits. Cover a hit on the near corner, the entire rotated frame,
/// the snapped cell and the rider. A boosted step moves at most 0.35 m
/// horizontally with two half-metre rises, and exits are within 2 m.
pub const NEIGHBOR_RANGE: f32 = BLOCK_REACH + LENGTH + WIDTH + 3.;

pub fn neighbor_bounds(center: [f32; 3]) -> CollisionBox {
    CollisionBox {
        min: center.map(|v| v - NEIGHBOR_RANGE),
        max: center.map(|v| v + NEIGHBOR_RANGE),
    }
}

impl VehiclePose {
    pub fn new(position: [f32; 3], yaw: f32) -> Result<Self, Blocked> {
        if !position.iter().all(|v| v.is_finite()) || !yaw.is_finite() || yaw.abs() > TAU {
            return Err(Blocked::InvalidPose);
        }
        let pose = Self { position, yaw };
        in_world(pose.bounds())?;
        Ok(pose)
    }

    pub fn position(self) -> [f32; 3] {
        self.position
    }

    pub fn yaw(self) -> f32 {
        self.yaw
    }

    pub fn forward(self) -> [f32; 3] {
        [self.yaw.sin(), 0., -self.yaw.cos()]
    }

    pub fn world_point(self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let [px, py, pz] = self.position;
        let (s, c) = self.yaw.sin_cos();
        [px + x * c - z * s, py + y, pz + x * s + z * c]
    }

    pub fn driver_feet(self) -> [f32; 3] {
        self.world_point(mount(VehicleSlot::Seat))
    }

    /// Conservative axis-aligned reservation, even on a bare frame. The
    /// maximum horizontal span at any yaw is hypot(WIDTH,LENGTH) < 2.61.
    pub fn bounds(self) -> CollisionBox {
        let [x, y, z] = self.position;
        let (s, c) = self.yaw.sin_cos();
        let dx = (c.abs() * WIDTH + s.abs() * LENGTH) * 0.5;
        let dz = (s.abs() * WIDTH + c.abs() * LENGTH) * 0.5;
        CollisionBox {
            min: [x - dx, y, z - dz],
            max: [x + dx, y + BODY_HEIGHT, z + dz],
        }
    }

    /// For placement, character collision and the other vehicles list.
    pub fn occupancy(self, occupied: bool) -> impl Iterator<Item = CollisionBox> {
        std::iter::once(self.bounds()).chain(occupied.then(|| actor_bounds(self.driver_feet())))
    }

    /// Crosshair distance to the oriented body. Unlike the conservative
    /// reservation, its empty diagonal corners cannot be selected. Use
    /// Neighborhood::target_distance for occlusion, including unknown cells.
    pub fn ray_distance(self, feet: [f32; 3], yaw: f32, pitch: f32) -> Option<f32> {
        self.intersect_ray(ViewRay::new(feet, yaw, pitch)?)
    }

    /// Test a candidate against an already prepared crosshair. The horizontal
    /// margin exceeds the rotated half-diagonal, including rounding at seams.
    pub fn intersect_ray(self, ViewRay { eye, direction }: ViewRay) -> Option<f32> {
        if [0, 2]
            .into_iter()
            .any(|i| (eye[i] - self.position[i]).abs() > BLOCK_REACH + OCCUPANCY_MARGIN)
        {
            return None;
        }
        let (s, c) = self.yaw.sin_cos();
        let local = |[x, y, z]: [f32; 3]| [x * c + z * s, y, -x * s + z * c];
        let origin = local(std::array::from_fn(|i| eye[i] - self.position[i]));
        let body = CollisionBox {
            min: [-WIDTH / 2., 0., -LENGTH / 2.],
            max: [WIDTH / 2., BODY_HEIGHT, LENGTH / 2.],
        };
        let (distance, _) = equipment::ray_box(origin, local(direction), body)?;
        (distance <= BLOCK_REACH).then_some(distance)
    }
}

fn in_world(b: CollisionBox) -> Result<(), Blocked> {
    let limit = WORLD_LIMIT as f32;
    if b.min[1] < 0.
        || b.max[1] > WORLD_HEIGHT as f32
        || [0, 2]
            .iter()
            .any(|&i| b.min[i] < -limit || b.max[i] > limit)
    {
        return Err(Blocked::OutsideWorld);
    }
    Ok(())
}

/// Borrow only nearby actors (feet) and other vehicles' occupancy boxes.
/// Exclude this vehicle and its driver / prospective rider from both lists.
pub struct Neighborhood<'a> {
    pub map: &'a Grid,
    pub actors: &'a [[f32; 3]],
    pub vehicles: &'a [CollisionBox],
}
