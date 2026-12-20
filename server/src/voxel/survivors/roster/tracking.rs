//! Private navigation hints, independent of nearby columns or an open panel.
use super::{Character, Error, Patrol, Resident, ResidentRecord, Roster, Uuid, WorldClock};
use exa_protocol::community::{Scores, Tracking};
use std::ops::Bound::{Excluded, Unbounded};

#[cfg(test)]
mod tests;

pub const TRACKING_PAGE_SIZE: usize = 16;

/// One read of the current life. Neither rows nor cursors grant interaction
/// rights. Delivery still needs the live session, access, panel and inventory.
#[derive(Debug, PartialEq)]
pub struct TrackingPage {
    pub scores: Scores,
    pub tick: u64,
    /// All outstanding claims of this life, including those before the cursor.
    pub total: usize,
    pub rows: Vec<Tracking>,
    /// Last returned ID only if a further row existed at this read.
    pub next_after: Option<u32>,
}

impl Roster {
    /// First advance the roster independently. Supply the login UUID from
    /// the connection and the current Character from the authoritative life.
    /// Only the exclusive ID bound and optional 1..=16 limit are user choices.
    ///
    /// Each page is live. A removed or arbitrary cursor still works, even
    /// u32::MAX (empty tail). New claims at or below it need a fresh first
    /// page. Expired or delivered claims disappear from both rows and total.
    pub fn tracking_page(
        &self,
        clock: WorldClock,
        login: Uuid,
        owner: Character,
        after: Option<u32>,
        limit: Option<usize>,
    ) -> Result<TrackingPage, Error> {
        if clock.elapsed_ticks() != self.now || self.now > i64::MAX as u64 {
            return Err(Error::InvalidClock);
        }
        if login != owner.uuid() {
            return Err(Error::InvalidLife);
        }
        let scores = Scores::from(self.living(owner)?);
        scores.validate().map_err(|_| Error::InvalidScores)?;
        let limit = limit.unwrap_or(TRACKING_PAGE_SIZE);
        if !(1..=TRACKING_PAGE_SIZE).contains(&limit) {
            return Err(Error::Capacity);
        }

        let mut page = TrackingPage {
            scores,
            tick: self.now,
            total: 0,
            rows: Vec::new(),
            next_after: None,
        };
        let Some(ids) = self.claims.get(&owner) else {
            return Ok(page);
        };
        page.total = ids.len();
        if ids.is_empty() || page.total > self.ids.len() || page.total > self.deadlines.len() {
            return Err(Error::Stale);
        }
        let start = after.map_or(Unbounded, Excluded);
        for &id in ids.range((start, Unbounded)).take(limit + 1) {
            // Validate even the lookahead before promising a continuation.
            let row = self.tracking_row(id, owner)?;
            if page.rows.len() == limit {
                page.next_after = page.rows.last().map(|last| last.id);
                break;
            }
            page.rows.push(row);
        }
        Ok(page)
    }

    fn tracking_row(&self, id: u32, owner: Character) -> Result<Tracking, Error> {
        // A broken secondary index must fail the whole page, including a
        // dangling ECS handle (the normal internal read assumes it is valid).
        let handle = *self.ids.get(&id).ok_or(Error::Stale)?;
        let resident = *self
            .world
            .get::<&Resident>(handle)
            .map_err(|_| Error::Stale)?;
        let facts = resident.patrol.facts();
        if facts.identity.network_id != id
            || !self.uuids.contains(&facts.identity.uuid)
            || !Patrol::valid_structure(self.seed, facts)
        {
            return Err(Error::InvalidPatrol);
        }

        // Reuse the restore checks for the stored revision, stock and notice.
        // A due claim requires a standing to settle. Never supply one here:
        // only advance() on the roster may charge a default and remove it.
        let ledger = ResidentRecord::from(resident).checked_ledger(self.now, |claimant| {
            (claimant == owner).then_some(owner).ok_or(Error::Stale)
        })?;
        let current = ledger.advance(self.now, None)?.after;
        let row =
            Tracking::from_ledger(id, facts.position, current, owner).map_err(|_| Error::Stale)?;
        if !self.deadlines.contains(&(row.deadline, id)) {
            return Err(Error::Stale);
        }
        Ok(row)
    }
}
