//! Shared public facts for one resident. No viewer, session or interaction grant.
use super::{Error, ResidentRecord, Roster, WorldClock};
use exa_protocol::community::{Notice, Resident as PublicResident};

#[cfg(test)]
mod tests;

impl Roster {
    /// Advance the roster once in the world, then supply a row from public_scene
    /// under the same world borrow. Visibility, global index consistency and
    /// frame completeness remain the caller's responsibility.
    pub fn notice(
        &self,
        clock: WorldClock,
        resident: &PublicResident,
        simulation_tick: u64,
    ) -> Result<Notice, Error> {
        self.check_projection_clock(clock)?;

        let id = resident.id;
        let entry = self.checked_resident(id)?;
        if entry.last_step.is_some_and(|last| last > simulation_tick)
            || *resident != entry.public(simulation_tick)
        {
            return Err(Error::Stale);
        }

        let ledger = ResidentRecord::from(entry)
            .checked_ledger(self.now, |owner| self.living(owner).map(|s| s.owner))?;
        if let Some(claim) = ledger.request().and_then(|request| request.claim) {
            let due = ledger.deadline().ok_or(Error::Stale)?;
            if due <= self.now
                || !self.deadlines.contains(&(due, id))
                || !self
                    .claims
                    .get(&claim.owner)
                    .is_some_and(|ids| ids.contains(&id))
            {
                return Err(Error::Stale);
            }
        }

        // Only Roster::advance may settle defaults. Sleeping ledgers can
        // cross many unclaimed expirations and caravans on this copy.
        let current = ledger.advance(self.now, None)?.after;
        let notice = Notice::from_ledger(id, current).map_err(|_| Error::Stale)?;
        notice
            .validate_for(resident, self.now, None, None)
            .map_err(|_| Error::Stale)?;
        Ok(notice)
    }
}
