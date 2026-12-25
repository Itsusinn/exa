//! Publish optional residents at the last validation boundary of commit_column.
use super::{pending_tool, ZombieCandidate};
use crate::voxel::{
    survivors::{
        actor_bounds,
        roster::{Error, External},
        FirstExploration,
    },
    VoxelWorld,
};
use anyhow::{ensure, Context};
use exa_protocol::{valid_position, ContainerSnapshot, GameMode};
use exa_simulation::{equipment::CollisionBox, grid::Grid};

#[cfg(test)]
mod tests;

impl VoxelWorld {
    pub(in crate::voxel) fn publish_residents(
        &mut self,
        column: [i32; 2],
        staged: &Grid,
        generated: &[ContainerSnapshot],
        zombie: Option<ZombieCandidate>,
    ) -> anyhow::Result<()> {
        let spawn = self.spawn_sites.first().copied();
        if self.mode != GameMode::Survival
            || generated.is_empty()
            || !spawn.is_some_and(valid_position)
        {
            return Ok(());
        }

        ensure!(
            self.clock.elapsed_ticks() <= self.tick && self.tick <= i64::MAX as u64,
            "invalid exploration clock in column {column:?}"
        );
        // open_or_create and restore already installed the roster. A bare
        // world may select Survival after bootstrap but before the first login.
        self.ensure_new_roster()?;
        let plan = FirstExploration {
            mode: self.mode,
            seed: self.world_seed,
            column,
            known: &self.terrain,
            staged,
            generated,
            spawn,
            zombie: zombie.map(|n| n.position),
        };
        let sites = plan.candidates();
        if sites.is_empty() {
            return Ok(());
        }
        let roster = self
            .frontier
            .roster
            .as_mut()
            .context("missing exploration roster")?;
        let fleet = &self.frontier.fleet;
        let external = External {
            other_entities: self.npcs.len() as usize + usize::from(zombie.is_some()),
            taken: &|id, uuid| {
                !self.npcs.accepts(id, uuid)
                    || zombie.is_some_and(|n| n.network_id == id || n.uuid == uuid)
                    || self
                        .players
                        .iter()
                        .any(|(&key, p)| key == id || p.profile.uuid == Some(uuid))
                    || self.saved_players.contains_key(&uuid)
                    || self.restored_instances.contains(&uuid)
                    || fleet.tool_owner(&uuid).is_some()
                    || pending_tool(generated, uuid)
            },
            occupied: &|area: CollisionBox| {
                let blocks = |p| area.overlaps(&actor_bounds(p));
                // The entire 3x2 bypass plus a body radius fits in this
                // query, including a sleeping NPC across a cell boundary.
                let center = std::array::from_fn(|i| (area.min[i] + area.max[i]) * 0.5);
                zombie.is_some_and(|n| blocks(n.position))
                    || self
                        .players
                        .values()
                        .any(|p| blocks(p.character.body.position))
                    || self
                        .npcs
                        .nearby(center, 4.)
                        .any(|(_, n)| blocks(n.body.position))
                    || fleet.obstacles(area, None).any(|b| area.overlaps(&b))
            },
        };

        // create rechecks both resident indices and the remaining budget
        // after each insertion. At a fixed clock the first success has
        // validated the seed and settled all due entries. Later candidates
        // can only lack space, a valid patrol, or a free key/slot. Never
        // return an error to terrain after publishing a resident.
        let mut published = false;
        for site in sites {
            let identity = site.identity();
            match roster.create(&plan, identity, self.clock, external) {
                Ok(()) => published = true,
                Err(Error::Capacity | Error::Conflict | Error::InvalidPatrol) => {}
                Err(error) if !published => {
                    anyhow::bail!(
                        "create resident {identity:?} at {:?}: {error:?}",
                        self.clock
                    );
                }
                Err(error) => {
                    tracing::error!(?identity, ?error, clock = ?self.clock,
                        "unexpected resident error after insertion, completing column");
                }
            }
        }
        self.survival_dirty |= published;
        Ok(())
    }
}
