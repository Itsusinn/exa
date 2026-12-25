//! One ordered ground set per connection, retained across character lives.
//! Use the validated login catalog for every message. Any error is fatal:
//! disconnect and discard the cache along with the rest of the session.

use exa_protocol::{
    frontier::ground::{Error as ProtocolError, GroundPage, GroundState, GroundUpdate},
    GroundItem3d, ItemRegistry,
};
use std::collections::HashSet;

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

struct Staging {
    expected: GroundState,
    uuids: HashSet<[u8; 16]>,
}

pub struct GroundCache {
    recipient: Recipient,
    failed: bool,
    staging: Option<Staging>,
    adopted: Option<GroundState>,
    changed_at: Option<u64>,
    // Before first adoption this storage is private to the page assembler.
    rows: Vec<GroundItem3d>,
    // Only large sets need a persistent membership index for Delta.
    ids: HashSet<u32>,
}

impl GroundCache {
    pub fn new(recipient: Recipient) -> Result<Self, Error> {
        if !(1..=i32::MAX as u32).contains(&recipient.player_id) {
            return Err(Error::Protocol(ProtocolError::PlayerId));
        }
        Ok(Self {
            recipient,
            failed: false,
            staging: None,
            adopted: None,
            changed_at: None,
            rows: Vec::new(),
            ids: HashSet::new(),
        })
    }

    pub fn state(&self) -> Option<GroundState> {
        self.adopted
    }

    /// Only published rows, including when the final page has just arrived.
    pub fn rows(&self) -> &[GroundItem3d] {
        if self.adopted.is_some() {
            &self.rows
        } else {
            &[]
        }
    }

    /// Pair with the connection generation when caching a projection.
    pub fn changed_at(&self) -> Option<u64> {
        self.changed_at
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
        if self.adopted.is_some() {
            return Err(Error::UnexpectedPage);
        }
        let expected = self.staging.as_ref().map_or(
            GroundState {
                player_id: self.recipient.player_id,
                ..page.state
            },
            |batch| batch.expected,
        );
        if self.rows.len() == expected.total && self.staging.is_some() {
            return Err(Error::UnexpectedPage);
        }
        page.validate_for(expected, self.rows.len(), catalog)
            .map_err(Error::Protocol)?;

        // Only allocate from a protocol-checked total. Page-local uniqueness
        // was checked above. Check the entire page against earlier pages
        // before changing either index or appending any rows.
        if self.staging.is_none() {
            self.rows.reserve_exact(expected.total);
            self.ids.reserve(expected.total);
        }
        let batch = self.staging.get_or_insert_with(|| Staging {
            expected,
            uuids: HashSet::new(),
        });
        for row in page.rows() {
            if self.ids.contains(&row.id) {
                return Err(Error::Protocol(ProtocolError::DuplicateId));
            }
            if row
                .instance
                .is_some_and(|tool| batch.uuids.contains(&tool.uuid))
            {
                return Err(Error::Protocol(ProtocolError::DuplicateUuid));
            }
        }
        for row in page.into_rows() {
            self.ids.insert(row.id);
            if let Some(tool) = row.instance {
                batch.uuids.insert(tool.uuid);
            }
            self.rows.push(row);
        }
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
        let staged = self.staging.as_ref().map(|batch| batch.expected);
        if let Some(state) = staged {
            if self.rows.len() != state.total {
                return Err(Error::Incomplete {
                    received: self.rows.len(),
                    total: state.total,
                });
            }
        }
        let next = update
            .validate_for(
                self.recipient.player_id,
                tick,
                &inline,
                staged,
                self.adopted,
                catalog,
            )
            .map_err(Error::Protocol)?;
        let change = match update {
            GroundUpdate::Inline => {
                if self.adopted.is_some() {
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
                    if !self.ids.contains(&id) {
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
        if cache.adopted.is_none_or(|old| old.total != self.next.total) {
            cache.changed_at = Some(self.next.tick);
            match self.change {
                Change::Keep => {}
                Change::Inline(rows) => {
                    cache.rows = rows;
                    cache.ids = HashSet::new();
                }
                Change::Remove(ids) => {
                    // A delta contains at most 16 distinct IDs. Avoid hashing
                    // every surviving row for the common single pickup.
                    if let [id] = ids.as_slice() {
                        cache.rows.retain(|row| row.id != *id);
                    } else {
                        cache.rows.retain(|row| !ids.contains(&row.id));
                    }
                    for id in ids {
                        cache.ids.remove(&id);
                    }
                }
            }
        }
        cache.staging = None;
        cache.adopted = Some(self.next);
    }
}
