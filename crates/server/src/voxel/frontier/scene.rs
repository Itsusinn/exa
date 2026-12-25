//! Project only public facts from a completed simulation step.
use crate::voxel::{fleet, survivors::roster::Roster, LifePhase, VoxelWorld};
use anyhow::{ensure, Context, Result};
use exa_protocol::{
    column_at,
    community::Resident,
    frontier::PublicScene,
    valid_column,
    vehicle::{Driver, VehicleSnapshot, VehicleTarget},
    Actor3d, GameMode, VIEW_RADIUS,
};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

const _: () = assert!(fleet::MAX_VEHICLES == exa_protocol::frontier::MAX_VEHICLES);

fn columns([x, z]: [i32; 2]) -> impl Iterator<Item = [i32; 2]> {
    (-VIEW_RADIUS..=VIEW_RADIUS)
        .flat_map(move |dx| (-VIEW_RADIUS..=VIEW_RADIUS).map(move |dz| [x + dx, z + dz]))
        .filter(|&c| valid_column(c))
}

impl VoxelWorld {
    /// Call after player, NPC and resident updates, with the complete output of
    /// npcs.actors for this viewer. Keep the same world borrow until the rows
    /// and actor slice are paired. Discard the entire frame on failure.
    pub fn public_scene(&self, viewer: u32, actors: &[Actor3d]) -> Result<PublicScene> {
        let position = self
            .players
            .get(&viewer)
            .context("unknown scene viewer")?
            .character
            .body
            .position;
        let center = column_at(position);
        ensure!(
            position.into_iter().all(f32::is_finite) && valid_column(center),
            "invalid scene viewer position"
        );
        let roster = match (self.mode, self.frontier.roster.as_ref()) {
            (GameMode::Survival, Some(roster)) => Some(roster),
            (GameMode::Sandbox, None) => None,
            _ => anyhow::bail!("public scene roster and mode disagree"),
        };
        self.check_scene_players(roster, actors)?;

        let fleet = &self.frontier.fleet;
        let mut visible: Vec<_> = fleet.in_columns(columns(center)).collect();
        // All player actors are global. Never search the whole fleet for
        // their seats. Check both directions even for cars already nearby.
        for &id in self.players.keys() {
            if let Some(car) = fleet.driven_by(id) {
                ensure!(car.driver == Some(id), "stale driver index for player {id}");
                visible.push(car);
            }
        }
        visible.sort_unstable_by_key(|v| v.id);
        visible.dedup_by_key(|v| v.id);
        let vehicles = visible
            .into_iter()
            .map(|v| self.public_vehicle(v))
            .collect::<Result<_>>()?;

        let mut residents = Vec::new();
        if let Some(roster) = roster {
            for id in roster.nearby(columns(center)) {
                let facts = roster.patrol(id).context("missing indexed patrol")?.facts();
                ensure!(
                    facts.identity.network_id == id,
                    "resident index mismatch for {id}"
                );
                residents.push(Resident {
                    id,
                    faction: facts.identity.faction as u8,
                    position: facts.position,
                    yaw: facts.yaw,
                    greeting: roster.greeting(id, self.tick),
                });
            }
        }
        let scene = PublicScene::new(vehicles, residents)
            .map_err(|e| anyhow::anyhow!("invalid public rows: {e:?}"))?;
        scene
            .validate_for(position, actors)
            .map_err(|e| anyhow::anyhow!("inconsistent public frame: {e:?}"))?;
        Ok(scene)
    }

    // Only the bounded player table needs matching. Do not index or clone
    // thousands of zombies, or walk the actor slice once per occupied seat.
    fn check_scene_players(&self, roster: Option<&Roster>, actors: &[Actor3d]) -> Result<()> {
        let mut expected = BTreeMap::new();
        let mut profiles = BTreeSet::new();
        for (&id, p) in &self.players {
            if let Some(roster) = roster {
                let uuid = p.profile.uuid.context("missing survival scene profile")?;
                ensure!(profiles.insert(uuid), "duplicate survival scene profile");
                roster
                    .check_life(uuid, p.character.life)
                    .map_err(|e| anyhow::anyhow!("invalid scene life for player {id}: {e:?}"))?;
            }
            if p.life_phase() != LifePhase::AwaitingSuccessor {
                expected.insert(id, p);
            }
        }
        for actor in actors {
            if actor.id > i32::MAX as u32 && actor.kind == 1 {
                continue;
            }
            let id = actor.id;
            let p = expected
                .remove(&id)
                .with_context(|| format!("unexpected scene actor {id}"))?;
            ensure!(
                actor.kind == 0
                    && actor.position == p.character.body.position
                    && actor.yaw == p.character.yaw
                    && actor.hp == p.character.hp
                    && actor.max_hp == 100,
                "stale scene actor {id}"
            );
        }
        ensure!(expected.is_empty(), "missing scene player");
        Ok(())
    }

    fn public_vehicle(&self, car: &fleet::Vehicle) -> Result<VehicleSnapshot> {
        // Fleet already owns a checked VehiclePose and DriveState. Static
        // support belongs to world commits, not to each recipient's view.
        let pose = car.state.pose;
        let driver = if let Some(id) = car.driver {
            let p = self
                .players
                .get(&id)
                .context("unregistered vehicle driver")?;
            // check_scene_players already matched each survival profile and
            // generation exactly once. As in checkpoint_driver, a closed
            // channel does not remove the body before unregister.
            ensure!(
                self.mode == GameMode::Survival
                    && self
                        .frontier
                        .fleet
                        .driven_by(id)
                        .is_some_and(|v| std::ptr::eq(v, car))
                    && p.life_phase() == LifePhase::Alive
                    && (1..=100).contains(&p.character.hp)
                    && p.character.death_cause.is_none()
                    && p.character.body.position == pose.driver_feet(),
                "invalid occupied seat for player {id}"
            );
            Some(Driver {
                player_id: id,
                yaw: p.character.yaw,
                pitch: p.character.pitch,
            })
        } else {
            None
        };
        VehicleSnapshot::new(
            VehicleTarget {
                id: car.id.get(),
                revision: car.revision,
            },
            pose.position(),
            pose.yaw(),
            car.state.speed_mm_s(),
            car.assembly,
            driver,
        )
        .context("invalid public vehicle")
    }
}
