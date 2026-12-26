//! One ordered ground set per connection, retained across character lives.
//! Use the validated login catalog for every message. Any error is fatal:
//! disconnect and discard the cache along with the rest of the session.

use exa_protocol::{
    frontier::ground::{Error as ProtocolError, GroundPage, GroundState, GroundUpdate},
    GroundItem3d, ItemRegistry,
};
use std::collections::HashSet;

mod view;
pub use view::GroundView;
use view::PagedIndex;

#[cfg(test)]
mod tests;

/// Tag messages at their source. A reconnect can reuse a player ID and tick.
/// The local connection generation is independent of character life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recipient {
    pub connection: u64,
    pub player_id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    FailedConnection,
    WrongConnection,
    Protocol(ProtocolError),
    UnexpectedPage,
    Incomplete { received: usize, total: usize },
    MissingRemoval(u32),
    ChangedRow(u32),
}

enum Baseline {
    Empty,
    Receiving {
        expected: GroundState,
        uuids: HashSet<[u8; 16]>,
    },
    // Complete and immutable until the matching world is adopted.
    Staged(GroundState),
    Published {
        state: GroundState,
        changed_at: u64,
    },
}

pub struct GroundCache {
    recipient: Recipient,
    failed: bool,
    baseline: Baseline,
    // Pages build the final storage in place. Only Published exposes it.
    rows: Vec<GroundItem3d>,
    index: PagedIndex,
}

impl GroundCache {
    pub fn new(recipient: Recipient) -> Result<Self, Error> {
        if !(1..=i32::MAX as u32).contains(&recipient.player_id) {
            return Err(Error::Protocol(ProtocolError::PlayerId));
        }
        Ok(Self {
            recipient,
            failed: false,
            baseline: Baseline::Empty,
            rows: Vec::new(),
            index: PagedIndex::default(),
        })
    }

    pub fn state(&self) -> Option<GroundState> {
        match self.baseline {
            Baseline::Published { state, .. } => Some(state),
            _ => None,
        }
    }

    /// Only published rows, including when the final page has just arrived.
    pub fn rows(&self) -> &[GroundItem3d] {
        if self.state().is_some() {
            &self.rows
        } else {
            &[]
        }
    }

    /// Pair with the connection generation when caching a projection.
    pub fn changed_at(&self) -> Option<u64> {
        match self.baseline {
            Baseline::Published { changed_at, .. } => Some(changed_at),
            _ => None,
        }
    }

    fn check_source(&self, source: Recipient) -> Result<(), Error> {
        if self.failed {
            return Err(Error::FailedConnection);
        }
        if source.connection != self.recipient.connection {
            return Err(Error::WrongConnection);
        }
        if source.player_id != self.recipient.player_id {
            return Err(Error::Protocol(ProtocolError::PlayerId));
        }
        Ok(())
    }

    pub fn stage(
        &mut self,
        source: Recipient,
        page: GroundPage,
        catalog: &ItemRegistry,
    ) -> Result<(), Error> {
        self.check_source(source)
            .and_then(|()| self.append(page, catalog))
            .inspect_err(|_| self.failed = true)
    }

    fn append(&mut self, page: GroundPage, catalog: &ItemRegistry) -> Result<(), Error> {
        let start = self.rows.len();
        let (expected, mut uuids) = match &mut self.baseline {
            Baseline::Empty => {
                let expected = GroundState {
                    player_id: self.recipient.player_id,
                    ..page.state
                };
                page.validate_for(expected, 0, catalog)
                    .map_err(Error::Protocol)?;
                // Reserve only after checking the total. Reuse a single-page
                // baseline directly and skip lookups against an empty index.
                self.rows = page.into_rows();
                self.rows.reserve_exact(expected.total - self.rows.len());
                self.index.reserve(expected.total);
                (expected, HashSet::new())
            }
            Baseline::Receiving { expected, uuids } => {
                page.validate_for(*expected, start, catalog)
                    .map_err(Error::Protocol)?;
                // Check the entire page against earlier pages before mutating
                // either index. The protocol checked page-local uniqueness.
                for row in page.rows() {
                    if self.index.contains(row.id) {
                        return Err(Error::Protocol(ProtocolError::DuplicateId));
                    }
                    if row.instance.is_some_and(|tool| uuids.contains(&tool.uuid)) {
                        return Err(Error::Protocol(ProtocolError::DuplicateUuid));
                    }
                }
                self.rows.extend(page.into_rows());
                (*expected, std::mem::take(uuids))
            }
            Baseline::Staged(_) | Baseline::Published { .. } => return Err(Error::UnexpectedPage),
        };

        // Only later pages need this page's UUIDs. Drop the accumulated set
        // when the tail arrives, even if the world is delayed or discarded.
        let complete = self.rows.len() == expected.total;
        for row in &self.rows[start..] {
            self.index.insert(row);
            if let Some(tool) = row.instance.filter(|_| !complete) {
                uuids.insert(tool.uuid);
            }
        }
        self.baseline = if complete {
            Baseline::Staged(expected)
        } else {
            Baseline::Receiving { expected, uuids }
        };
        Ok(())
    }

    /// Supply FrontierSnapshot.tick and move Snapshot3d.items here after
    /// checking the enclosing snapshot. No publication until Candidate::adopt.
    pub fn prepare(
        &mut self,
        source: Recipient,
        tick: u64,
        update: &GroundUpdate,
        inline: Vec<GroundItem3d>,
        catalog: &ItemRegistry,
    ) -> Result<Candidate<'_>, Error> {
        let (next, change) = self
            .check_source(source)
            .and_then(|()| self.plan(tick, update, inline, catalog))
            .inspect_err(|_| self.failed = true)?;
        Ok(Candidate {
            cache: self,
            next,
            change,
        })
    }

    fn plan(
        &self,
        tick: u64,
        update: &GroundUpdate,
        inline: Vec<GroundItem3d>,
        catalog: &ItemRegistry,
    ) -> Result<(GroundState, Change), Error> {
        let (staged, previous) = match self.baseline {
            Baseline::Empty => (None, None),
            Baseline::Receiving { expected, .. } => {
                return Err(Error::Incomplete {
                    received: self.rows.len(),
                    total: expected.total,
                });
            }
            Baseline::Staged(expected) => (Some(expected), None),
            Baseline::Published { state, .. } => (None, Some(state)),
        };
        let next = update
            .validate_for(
                self.recipient.player_id,
                tick,
                &inline,
                staged,
                previous,
                catalog,
            )
            .map_err(Error::Protocol)?;
        let change = match update {
            GroundUpdate::Inline => {
                if previous.is_some() {
                    // The protocol already bounded the difference to 0..=16.
                    // Even on transition from Delta this scans at most 1040 rows.
                    let mut prior = self.rows.iter();
                    for row in &inline {
                        let old = prior
                            .find(|old| old.id == row.id)
                            .ok_or(Error::ChangedRow(row.id))?;
                        // PartialEq alone treats signed zeros as identical.
                        if old != row
                            || old.position.map(f32::to_bits) != row.position.map(f32::to_bits)
                        {
                            return Err(Error::ChangedRow(row.id));
                        }
                    }
                }
                Change::Inline(inline)
            }
            GroundUpdate::Paged { .. } => Change::Keep,
            GroundUpdate::Delta { removed, .. } if removed.is_empty() => Change::Keep,
            GroundUpdate::Delta { removed, .. } => {
                for &id in removed {
                    if !self.index.contains(id) {
                        return Err(Error::MissingRemoval(id));
                    }
                }
                Change::Remove(removed.clone())
            }
        };
        Ok((next, change))
    }
}

enum Change {
    Keep,
    Inline(Vec<GroundItem3d>),
    Remove(Vec<u32>),
}

/// Exclusively borrows the exact cache that was checked. Dropping this
/// candidate leaves both the published and staged sets untouched.
#[must_use = "adopt only after validating the entire world frame"]
pub struct Candidate<'a> {
    cache: &'a mut GroundCache,
    next: GroundState,
    change: Change,
}

impl Candidate<'_> {
    pub fn adopt(self) {
        let cache = self.cache;
        // With edits and insertions forbidden, count identifies every change.
        if let Baseline::Published { state, .. } = &mut cache.baseline {
            if state.total == self.next.total {
                *state = self.next;
                return;
            }
        }
        match self.change {
            Change::Keep => {}
            Change::Inline(rows) => {
                cache.rows = rows;
                cache.index = PagedIndex::default();
            }
            Change::Remove(ids) => cache.index.apply_removals(&mut cache.rows, &ids),
        }
        cache.baseline = Baseline::Published {
            state: self.next,
            changed_at: self.next.tick,
        };
    }
}
