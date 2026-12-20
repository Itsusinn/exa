//! World-owned frontier facts. Only calendar and profile transitions run
//! here. No exploration, gameplay commands or checkpoint I/O.
use super::{
    survival::SurvivalArchive,
    survivors::roster::{Roster, Snapshot},
    *,
};
use crate::frontier_data::{Data, Restored};

#[cfg(test)]
mod occupancy;
#[cfg(test)]
mod tests;

impl VoxelWorld {
    /// Both fresh spawns and saved positions use the live local indices.
    /// An occupied seat extends above the parked vehicle's body.
    pub(super) fn frontier_occupied(&self, position: [f32; 3]) -> bool {
        let area = survivors::actor_bounds(position);
        self.frontier
            .fleet
            .obstacles(area, None)
            .any(|other| area.overlaps(&other))
            || self
                .frontier
                .roster
                .as_ref()
                .is_some_and(|roster| roster.occupied(area))
    }

    /// Mode is selected after building the terrain. Bare worlds may also
    /// reach registration with the mode selected but no profiles yet.
    pub(super) fn ensure_new_roster(&mut self) -> Result<()> {
        if self.mode == GameMode::Survival && self.frontier.roster.is_none() {
            self.frontier.roster = Some(self.new_roster()?);
        }
        Ok(())
    }

    fn new_roster(&self) -> Result<Roster> {
        anyhow::ensure!(
            self.saved_players.is_empty()
                && self.survival.lives.is_empty()
                && self.players.values().all(|p| p.uuid.is_none()),
            "missing roster for existing survival profiles"
        );
        Roster::from_v28(self.world_seed, self.clock, &self.survival.lives)
            .map_err(|e| anyhow::anyhow!("initialize survival roster: {e:?}"))
    }

    /// After restore_item_ids validates all players, lives and inventories.
    /// No exploration or backfill, including in already generated towns.
    pub(super) fn restore_legacy_frontier(&mut self, version: u32) -> Result<()> {
        anyhow::ensure!(version <= 28, "frontier archive required");
        anyhow::ensure!(self.frontier.roster.is_none(), "roster already initialized");
        if self.mode == GameMode::Survival {
            self.frontier.roster = Some(
                Roster::from_v28(self.world_seed, self.clock, &self.survival.lives)
                    .map_err(|e| anyhow::anyhow!("migrate survival roster: {e:?}"))?,
            );
        }
        Ok(())
    }

    pub(super) fn check_returning_profile(
        &self,
        uuid: [u8; 16],
        life: CharacterLife,
    ) -> Result<()> {
        self.frontier
            .roster
            .as_ref()
            .context("missing survival roster")?
            .check_life(uuid, life)
            .map_err(|e| anyhow::anyhow!("check returning character: {e:?}"))?;
        Ok(())
    }

    /// Only called on an active step. Advance the deadline index before
    /// publishing either clock. Roster::advance stages the entire due prefix.
    pub(super) fn advance_calendar(&mut self) -> Result<()> {
        // Both the region index and frontier checkpoint cap world ticks at
        // i64::MAX. Never settle a deadline for a step we cannot persist.
        anyhow::ensure!(self.tick < i64::MAX as u64, "world tick exhausted");
        let tick = self.tick + 1;
        let mut clock = self.clock;
        anyhow::ensure!(clock.elapsed_ticks() < u64::MAX, "world calendar exhausted");
        clock.advance_tick();
        if self.mode == GameMode::Survival {
            self.ensure_new_roster()?;
            self.frontier
                .roster
                .as_mut()
                .context("missing survival roster")?
                .advance(clock)
                .map_err(|e| anyhow::anyhow!("advance survival roster: {e:?}"))?;
        }
        self.clock = clock;
        self.tick = tick;
        Ok(())
    }

    /// Read-only, owned facts from one frame, including offline and dead
    /// profiles. A checkpoint writer can reuse its captured_survival via
    /// captured_frontier to avoid a second archive clone.
    pub fn frontier_snapshot(&self) -> Result<Data> {
        self.captured_frontier(self.captured_survival().as_ref())
    }

    pub(super) fn captured_frontier(&self, survival: Option<&SurvivalArchive>) -> Result<Data> {
        let as_of = self.clock.elapsed_ticks();
        anyhow::ensure!(
            as_of <= self.tick && self.tick <= i64::MAX as u64,
            "invalid frontier clocks"
        );
        let roster = match (self.mode, &self.frontier.roster, survival) {
            (GameMode::Survival, current, Some(archive)) => {
                // A bare survival map may be saved before registration or its first tick.
                let fresh;
                let roster = if let Some(roster) = current {
                    roster
                } else {
                    fresh = self.new_roster()?;
                    &fresh
                };
                let facts = roster
                    .snapshot(self.clock, &archive.lives)
                    .map_err(|e| anyhow::anyhow!("capture survival roster: {e:?}"))?;
                anyhow::ensure!(facts.seed == self.world_seed, "roster seed mismatch");
                facts
            }
            (GameMode::Sandbox, None, None) => Snapshot {
                seed: self.world_seed,
                as_of,
                residents: Vec::new(),
                scores: Vec::new(),
            },
            _ => anyhow::bail!("frontier mode or survival archive mismatch"),
        };
        let fleet = self.frontier.fleet.snapshot();
        let energy = self.frontier.energy;
        energy.check(&fleet)?;
        Ok(Data {
            fleet,
            roster,
            energy,
        })
    }
}

pub(super) fn retire(
    frontier: &mut Restored,
    clock: WorldClock,
    uuid: [u8; 16],
    life: CharacterLife,
) -> Result<()> {
    let roster = frontier
        .roster
        .as_mut()
        .context("missing survival roster")?;
    // Reject an unrelated generation even before retire processes time.
    let owner = roster
        .check_life(uuid, life)
        .map_err(|e| anyhow::anyhow!("check retiring character: {e:?}"))?;
    roster
        .retire(clock, owner)
        .map_err(|e| anyhow::anyhow!("retire survival character: {e:?}"))
}
