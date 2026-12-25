//! Per-recipient projection for one completed step. The disk checkpoint
//! (`frontier_snapshot`) has a separate lifetime and includes offline facts.
use crate::voxel::VoxelWorld;
use anyhow::{anyhow, ensure, Context, Result};
use exa_protocol::{
    frontier::{frame::FrontierSnapshot, notices::Notices},
    GameMode, Snapshot3d,
};

#[cfg(test)]
mod tests;

impl VoxelWorld {
    /// Build the original snapshot after all world updates, then call once
    /// under the same exclusive borrow, with the authenticated connection ID.
    /// Matching fields cannot prove provenance, NPC completeness or freshness.
    /// Recheck the connection on send and discard both parts on any failure.
    pub fn frontier_frame(&mut self, id: u32, snapshot: &Snapshot3d) -> Result<FrontierSnapshot> {
        self.check_frame_recipient(id, snapshot)?;
        let scene = self.public_scene(id, &snapshot.actors)?;

        // Project sleeping ledgers at the settled clock before refreshing
        // any selection. A panel may materialize that same projection. The
        // final validation binds it and the tracking page to these notices.
        let mut rows = Vec::with_capacity(scene.residents().len());
        for row in scene.residents() {
            let roster = self
                .frontier
                .roster
                .as_ref()
                .context("missing notice roster")?;
            rows.push(
                roster
                    .notice(self.clock, row, self.tick)
                    .map_err(|e| anyhow!("notice for resident {}: {e:?}", row.id))?,
            );
        }
        let notices = Notices::new(rows).map_err(|e| anyhow!("invalid frame notices: {e:?}"))?;
        let private = self.private_snapshot(id, &scene)?.map(Box::new);
        let frame = FrontierSnapshot {
            tick: self.tick,
            clock: self.clock,
            scene,
            notices,
            private,
        };
        frame
            .validate_for(self.mode, id, snapshot, self.registry)
            .map_err(|e| anyhow!("frontier frame for player {id}: {e:?}"))?;
        ensure!(
            self.players
                .get(&id)
                .is_some_and(|p| !p.connection.tx.is_closed()),
            "closed frame recipient {id}"
        );
        Ok(frame)
    }

    fn check_frame_recipient(&self, id: u32, snapshot: &Snapshot3d) -> Result<()> {
        let p = self
            .players
            .get(&id)
            .with_context(|| format!("missing frame recipient {id}"))?;
        ensure!(!p.connection.tx.is_closed(), "closed frame recipient {id}");
        ensure!(
            (1..=i32::MAX as u32).contains(&id),
            "invalid frame recipient {id}"
        );
        ensure!(
            self.clock.elapsed_ticks() <= self.tick && self.tick <= i64::MAX as u64,
            "invalid frontier clocks"
        );
        ensure!(
            snapshot.seq == p.connection.inputs.snapshot_seq(),
            "stale executed sequence for player {id}"
        );
        ensure!(
            snapshot.body == p.character.body && snapshot.flying == p.actions.flying,
            "stale movement for player {id}"
        );
        ensure!(
            snapshot.hp == p.character.hp && (0..=100).contains(&p.character.hp),
            "invalid health for player {id}"
        );
        ensure!(
            snapshot.inventory == p.character.inventory,
            "stale inventory for player {id}"
        );
        match (self.mode, snapshot.survival.as_deref()) {
            // Sandbox may retain a zero-HP actor while waiting for a spawn.
            (GameMode::Sandbox, None) => {}
            (GameMode::Survival, Some(view)) => {
                ensure!(
                    p.profile.uuid.is_some(),
                    "missing survival profile for player {id}"
                );
                let dead = p.character.life.died_at.is_some();
                ensure!(
                    view.life == p.character.life
                        && view.death_cause == p.character.death_cause
                        && p.character.life.generation != 0
                        && dead == (p.character.hp == 0)
                        && dead == p.character.death_cause.is_some()
                        && p.character.life.died_at.is_none_or(|at| at <= self.clock),
                    "inconsistent survival life for player {id}"
                );
                self.frontier
                    .roster
                    .as_ref()
                    .context("missing survival roster")?
                    .check_frame_origin(self.world_seed, self.clock)
                    .map_err(|e| anyhow!("frame roster for player {id}: {e:?}"))?;
            }
            _ => anyhow::bail!("snapshot mode mismatch for player {id}"),
        }
        Ok(())
    }
}
