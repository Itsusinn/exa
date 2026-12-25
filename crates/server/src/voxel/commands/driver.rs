//! The fleet owns the seat even when the vehicle has stopped or the
//! driver's body happens to be grounded. Call after authenticating the life.
use crate::voxel::{NeedsAction, VoxelWorld};

#[cfg(test)]
mod tests;

pub(in crate::voxel) const DISMOUNT: &str = "请先下车再操作。";

impl VoxelWorld {
    pub(in crate::voxel) fn driver_blocks_needs(&self, id: u32, action: &NeedsAction) -> bool {
        match action {
            NeedsAction::Use { .. }
            | NeedsAction::CancelRest { .. }
            | NeedsAction::CancelBandage { .. } => false,
            NeedsAction::Gather { .. }
            | NeedsAction::Claim
            | NeedsAction::StartRest
            | NeedsAction::Bandage { .. } => self.frontier.fleet.driven_by(id).is_some(),
        }
    }
}
