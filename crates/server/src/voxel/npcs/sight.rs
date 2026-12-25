//! Visibility for a single scheduled NPC pass. Only borrow world facts here.
//! Collect fresh local occupancy for each in-range, statically clear segment.
use super::{chest, clear_line_grid, GameMode, Grid};
use crate::frontier_data::Restored;
use exa_protocol::valid_position;
use exa_simulation::equipment::CollisionBox;

#[cfg(test)]
mod tests;

pub(super) struct Sight<'a> {
    pub(super) terrain: &'a Grid,
    pub(super) frontier: &'a Restored,
    pub(super) mode: GameMode,
}

impl Sight<'_> {
    // Called only inside Pursuit::at's lazy visibility check (< 13 m).
    pub(super) fn clear(&self, origin: [f32; 3], target: u32, point: [f32; 3]) -> bool {
        let (from, to) = (chest(origin), chest(point));
        if ![origin, point, from, to].into_iter().all(valid_position)
            || !clear_line_grid(from, to, self.terrain)
        {
            return false;
        }

        let area = CollisionBox {
            min: std::array::from_fn(|i| from[i].min(to[i])),
            max: std::array::from_fn(|i| from[i].max(to[i])),
        };
        self.frontier
            .with_local_obstacles(self.mode, target, area, |view| !view.blocks_line(from, to))
            == Some(true)
    }
}
