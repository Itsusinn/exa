//! Local support and swept clearance for planning and live route checks.

use super::{stand::Stand, Feet, DIRECTIONS};
use exa_protocol::{
    block_parts, road_step, valid_block, valid_position, AIR, GRAVEL, PLANK, WATER,
};
use exa_simulation::{grid::Grid, overlaps_block, overlaps_grid, RADIUS};

impl Stand {
    fn supported_by(self, block: u8) -> bool {
        if self.half_y % 2 == 0 {
            full(block)
        } else {
            road_step(block)
        }
    }

    /// Within half a metre of the current feet there is at most one walkable
    /// surface in the next column. No height map or scans down to bedrock.
    pub(super) fn neighbor(self, grid: &Grid, [dx, dz]: [i32; 2]) -> Option<Self> {
        let (x, y, z) = (self.x + dx, self.half_y / 2, self.z + dz);
        let at = grid.get([x, y, z]);
        let height = if road_step(at) {
            y * 2 + 1
        } else if self.half_y % 2 != 0 && matches!(at, GRAVEL | PLANK) {
            // Second lift in simulation::physics::climbs_step.
            y * 2 + 2
        } else if at == AIR {
            let below = grid.get([x, y - 1, z]);
            if full(below) {
                y * 2
            } else if self.half_y % 2 == 0 && road_step(below) {
                y * 2 - 1
            } else {
                return None;
            }
        } else {
            return None;
        };
        Some(Self {
            x,
            half_y: height,
            z,
        })
    }
}

fn full(block: u8) -> bool {
    valid_block(block) && !matches!(block, AIR | WATER) && block_parts(block).is_none()
}

/// Cover the entire swept rectangle, including for an off-centre start.
/// Adjacent samples are at most 0.5 m apart, less than the shared box width.
/// Calls are limited to offsets of at most one cell per axis.
fn clear(grid: &Grid, [x, _, z]: Feet, [tx, _, tz]: Feet, y: f32) -> bool {
    let nx = if x == tx { 0 } else { 2 };
    let nz = if z == tz { 0 } else { 2 };
    (0..=nx).all(|i| {
        (0..=nz).all(|j| {
            !overlaps_grid(
                [
                    x + (tx - x) * i as f32 * 0.5,
                    y,
                    z + (tz - z) * j as f32 * 0.5,
                ],
                grid,
            )
        })
    })
}

/// A first waypoint may recenter the actor on a supporting face that is
/// already under its footprint, even while straddling a cell boundary.
fn can_center(grid: &Grid, feet: Feet, stand: Stand) -> bool {
    let center = stand.feet();
    let cell = stand.support();
    let block = grid.get(cell);
    (feet[1] - center[1]).abs() <= 0.02
        && stand.supported_by(block)
        && overlaps_block([feet[0], cell[1] as f32, feet[2]], cell, block)
        && clear(grid, feet, center, center[1])
}

pub(super) fn anchor(grid: &Grid, [x, y, z]: Feet) -> Option<Stand> {
    let feet = [x, y, z];
    let base = Stand::nearest(feet);
    if can_center(grid, feet, base) {
        return Some(base);
    }
    for i in (x - RADIUS).floor() as i32..=(x + RADIUS).floor() as i32 {
        for k in (z - RADIUS).floor() as i32..=(z + RADIUS).floor() as i32 {
            let candidate = Stand { x: i, z: k, ..base };
            if candidate != base && can_center(grid, feet, candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

/// Both ends have known support. The source is already clear. Check the
/// whole horizontal sweep at the higher level, including the controller's
/// lift margin, and the landing at its actual height. Never step diagonally.
pub(super) fn traversable(grid: &Grid, a: Stand, b: Stand) -> bool {
    let from = a.feet();
    let to = b.feet();
    if a.half_y == b.half_y {
        let mid = [(from[0] + to[0]) * 0.5, from[1], (from[2] + to[2]) * 0.5];
        if a.half_y % 2 != 0 {
            // Two half treads can face away from each other, leaving a
            // metre-wide hole. A half-metre gap still fits under the box.
            let probe = [mid[0], mid[1].floor(), mid[2]];
            if ![a, b]
                .iter()
                .any(|s| overlaps_block(probe, s.support(), grid.get(s.support())))
            {
                return false;
            }
        }
        return !overlaps_grid(mid, grid) && !overlaps_grid(to, grid);
    }
    let top = from[1].max(to[1]);
    clear(grid, from, to, top)
        && (a.half_y > b.half_y || clear(grid, from, to, top + 0.01))
        && (a.half_y < b.half_y || !overlaps_grid(to, grid))
}

/// Use the original endpoints, including the initial feet for the first
/// segment. The instantaneous Y while falling off a tread is not a stance.
pub(in super::super) fn segment_clear(grid: &Grid, from: Feet, to: Feet) -> bool {
    if !valid_position(from) || !valid_position(to) {
        return false;
    }
    let a = Stand::nearest(from);
    let b = Stand::nearest(to);
    if b.feet() != to {
        return false;
    }
    if from != a.feet() || a == b {
        return can_center(grid, from, b);
    }
    let delta = [b.x - a.x, b.z - a.z];
    DIRECTIONS.contains(&delta)
        && a.supported_by(grid.get(a.support()))
        && !overlaps_grid(from, grid)
        && a.neighbor(grid, delta) == Some(b)
        && traversable(grid, a, b)
}
