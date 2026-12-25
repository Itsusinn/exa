//! Seat ownership is authoritative even at rest or with stale movement flags.
//! Keep this out of sight queries: drivers can still inspect visible equipment.
use super::{GameMode, Result, VoxelWorld};

#[cfg(test)]
mod tests;

impl VoxelWorld {
    pub(in crate::voxel) fn is_seated_survivor(&self, player: u32) -> bool {
        self.mode == GameMode::Survival && self.frontier.fleet.driven_by(player).is_some()
    }

    pub(in crate::voxel) fn require_external_access(&self, player: u32) -> Result<()> {
        anyhow::ensure!(
            !self.is_seated_survivor(player),
            "驾驶中无法进行此操作，请先下车。"
        );
        Ok(())
    }
}
