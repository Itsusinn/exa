//! Shared voxel targeting for authoritative edits and crosshair feedback.
use crate::{
    equipment::{ray_box, CollisionBox},
    grid::Grid,
    EYE_HEIGHT,
};
use exa_model::{player::PlayerInput, valid_position};

pub mod frontier;
pub mod resident;

/// Transform feet to a viewpoint without imposing a target-specific bounds check.
pub fn eye([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, y + EYE_HEIGHT, z]
}

/// Forward unit vector for a view in radians. Zero yaw faces negative Z.
pub fn view_direction(yaw: f32, pitch: f32) -> [f32; 3] {
    [
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    ]
}

/// One validated crosshair ray. Reach and occlusion belong to the target.
#[derive(Clone, Copy, Debug)]
pub struct ViewRay {
    pub(crate) eye: [f32; 3],
    pub(crate) direction: [f32; 3],
}

impl ViewRay {
    /// Vehicle queries require both the viewer and the eye to be in the world.
    pub fn new(feet: [f32; 3], yaw: f32, pitch: f32) -> Option<Self> {
        if !valid_position(feet) {
            return None;
        }
        Self::for_terrain(feet, yaw, pitch)
    }

    /// Block queries can start below the world if the eye is still inside.
    pub(crate) fn for_terrain(feet: [f32; 3], yaw: f32, pitch: f32) -> Option<Self> {
        let eye = eye(feet);
        if !valid_position(eye) || !PlayerInput::valid_view(yaw, pitch) {
            return None;
        }
        Some(Self {
            eye,
            direction: view_direction(yaw, pitch),
        })
    }

    pub fn box_distance(self, bounds: CollisionBox) -> Option<f32> {
        ray_box(self.eye, self.direction, bounds).map(|(distance, _)| distance)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockHit {
    pub position: [i32; 3],
    pub normal: [i32; 3],
}

pub fn target_block(map: &Grid, feet: [f32; 3], yaw: f32, pitch: f32) -> Option<BlockHit> {
    frontier::Obstacles::default().target_block(map, feet, yaw, pitch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_model::block::STONE;

    #[test]
    fn terrain_only_requires_an_in_world_eye_but_vehicles_also_require_valid_feet() {
        let mut map = Grid::empty();
        map.set([10, 1, 7], STONE);
        let below = [10.5, -0.25, 10.5];
        assert!(ViewRay::new(below, 0., 0.).is_none());
        assert_eq!(
            target_block(&map, below, 0., 0.).unwrap().position,
            [10, 1, 7]
        );

        let high = [10.5, exa_model::WORLD_HEIGHT as f32 - 1., 10.5];
        assert!(valid_position(high));
        assert!(ViewRay::new(high, 0., 0.).is_none());
        assert!(ViewRay::for_terrain(high, 0., 0.).is_none());
        assert!(ViewRay::for_terrain(below, f32::NAN, 0.).is_none());
    }

    #[test]
    fn first_hit_face_range_unknown_and_invalid_angles() {
        let mut map = Grid::empty();
        map.set([10, 2, 7], STONE);
        let feet = [10.5, 1.0, 10.5];
        assert_eq!(
            target_block(&map, feet, 0.0, 0.0),
            Some(BlockHit {
                position: [10, 2, 7],
                normal: [0, 0, 1],
            })
        );
        map.set([10, 2, 9], STONE);
        assert_eq!(
            target_block(&map, feet, 0.0, 0.0).unwrap().position,
            [10, 2, 9]
        );
        map.set([10, 2, 9], 255);
        assert!(target_block(&map, feet, 0.0, 0.0).is_none());
        assert!(target_block(&map, feet, f32::NAN, 0.0).is_none());
        assert!(target_block(&map, feet, 0.0, f32::INFINITY).is_none());
        assert!(target_block(&map, [10.5, 1.0, 15.0], 0.0, 0.0).is_none());
        assert!(target_block(&map, [-1.0, 1.0, 10.0], 0.0, 0.0).is_none());
    }
}
