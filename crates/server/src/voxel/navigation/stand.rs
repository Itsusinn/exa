//! Positions on the local walking graph, independent of terrain occupancy.

use super::Feet;

const RADIUS_XZ: i32 = 20;
const HALF_LEVELS: i32 = 16;

/// X/Z cell and twice the foot height. Never merge different floors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Stand {
    pub(super) x: i32,
    pub(super) half_y: i32,
    pub(super) z: i32,
}

impl Stand {
    pub(super) fn nearest([x, y, z]: Feet) -> Self {
        Self {
            x: x.floor() as i32,
            half_y: (y * 2.).round() as i32,
            z: z.floor() as i32,
        }
    }

    pub(super) fn feet(self) -> Feet {
        [
            self.x as f32 + 0.5,
            self.half_y as f32 * 0.5,
            self.z as f32 + 0.5,
        ]
    }

    pub(super) fn support(self) -> [i32; 3] {
        [self.x, (self.half_y - 1).div_euclid(2), self.z]
    }

    pub(super) fn inside(self, origin: Self) -> bool {
        (self.x - origin.x).abs() <= RADIUS_XZ
            && (self.z - origin.z).abs() <= RADIUS_XZ
            && (self.half_y - origin.half_y).abs() <= HALF_LEVELS
    }

    pub(super) fn estimate(self, end: Self) -> i32 {
        ((self.x - end.x).abs() + (self.z - end.z).abs()).max((self.half_y - end.half_y).abs())
    }
}
