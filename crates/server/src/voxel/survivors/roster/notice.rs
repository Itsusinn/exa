//! Shared public facts for one resident. No viewer, session or interaction grant.
use super::{Error, Patrol, Resident, ResidentRecord, Roster, WorldClock};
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
        if clock.elapsed_ticks() != self.now || self.now > i64::MAX as u64 {
            return Err(Error::InvalidClock);
        }

        // As in tracking_row, do not assume a secondary index is intact.
        let id = resident.id;
        let handle = *self.ids.get(&id).ok_or(Error::Stale)?;
        let entry = *self
            .world
            .get::<&Resident>(handle)
            .map_err(|_| Error::Stale)?;
        let facts = entry.patrol.facts();
        if facts.identity.network_id != id
            || !self.uuids.contains(&facts.identity.uuid)
            || !Patrol::valid_structure(self.seed, facts)
        {
            return Err(Error::InvalidPatrol);
        }
        let greeting = entry.last_step == Some(simulation_tick) && entry.greeting;
        if entry.last_step.is_some_and(|last| last > simulation_tick)
            || resident.faction != facts.identity.faction as u8
            || resident.position != facts.position
            || resident.yaw != facts.yaw
            || resident.greeting != greeting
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
