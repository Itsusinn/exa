//! Live session teardown. Keep the registered body until Leave succeeds.
use super::*;
use crate::{items::InstanceCheck, player_data::PlayerData};

impl VoxelWorld {
    /// Called only by unregister_player, which immediately removes the player
    /// and publishes this record. None leaves the normal pedestrian path intact.
    pub(in crate::voxel) fn park_disconnecting_driver(
        &mut self,
        id: u32,
    ) -> Result<Option<PlayerData>> {
        let Some(car) = self.frontier.fleet.driven_by(id) else {
            return Ok(None);
        };
        anyhow::ensure!(car.driver == Some(id), "occupied vehicle driver mismatch");
        let uuid = self.checkpoint_driver(id, car)?;
        anyhow::ensure!(
            self.saved_players
                .get(&uuid)
                .is_none_or(|old| old.uuid == uuid)
                && self.frontier.fleet.tool_owner(&uuid).is_none(),
            "conflicting driver identity"
        );
        let p = &self.players[&id];
        // Capture the original motion before zeroing it, even for a closed tx.
        let mut data = p.saved_data(uuid)?;
        let mut local = self
            .vehicle_neighbors(car.state.pose.position(), id, Some(car.id))
            .map_err(anyhow::Error::msg)?;
        let present = local.actors.len();
        let site = self.dismount_site(id, car, &[], &mut local)?;
        if let Some(feet) = site {
            data.pos = feet.map(f64::from);
        }
        // Without a site, retain the verified seat only as an offline hint.
        // Login must recheck occupancy or find a spawn before inserting a body.
        data.on_ground = site.is_some();
        data.motion = [0.; 3];
        self.validate_driver_record(p, &data)?;

        // Only real neighbors participate here, never search reservations.
        self.frontier
            .fleet
            .replace(
                car.id,
                car.revision,
                fleet::Change::Leave(id),
                &self.terrain,
                &local.actors[..present],
            )
            .map_err(|e| anyhow::anyhow!("cannot park disconnected vehicle: {e:?}"))?;
        // Slow-peer eviction can precede the network Logout command.
        self.survival_dirty = true;
        Ok(Some(data))
    }

    /// Preflight this profile alone. The checkpoint writer retains the
    /// cross-archive audit, including other offline owners and ground items.
    fn validate_driver_record(&self, player: &Player, data: &PlayerData) -> Result<()> {
        data.validate()?;
        let mut instances = InstanceCheck::default();
        for item in &data.inventory {
            let (key, tool) = crate::items::split_key(&item.id)?;
            persistence::validate_saved_id(key, WORLD_VERSION)?;
            anyhow::ensure!(
                item.count <= self.registry.stack_limit(key),
                "oversized driver stack"
            );
            instances.check(key, item.count, tool)?;
            if let Some(tool) = tool {
                anyhow::ensure!(
                    self.frontier.fleet.tool_owner(&tool.uuid).is_none(),
                    "driver tool already in vehicle cargo"
                );
            }
        }
        let mut life = survival::SurvivalArchive::default();
        life.record(data.uuid, player);
        life.validate(
            std::iter::once(data),
            self.clock,
            &mut instances,
            WORLD_VERSION,
        )
    }
}
