//! Ground rows follow the authoritative Vec order, including across pickups.
//! The first world on a connection uses Inline or a complete Paged baseline.
//! Subsequent large worlds always send Delta, even for zero removals. Keep
//! this state across lives and discard it at disconnect. Online insertions
//! and edits would need a new synchronization scheme.
//!
//! Serde checks local structure. Senders can use GroundPage::from_slice_for
//! to check the catalog at construction. Receivers must call validate_for.
//! The session owns ordered staging, global uniqueness, removal membership
//! and atomic adoption with the enclosing world. Reject the entire frame
//! and disconnect on mismatch.

use crate::{valid_position, GroundItem3d, ItemRegistry, MAX_ITEM_KEY};
use std::collections::HashSet;

mod wire;
pub use wire::inline;

#[cfg(test)]
mod tests;

pub const INLINE_LIMIT: usize = 1024;
pub const PAGE_SIZE: usize = 4096;
pub const MAX_ITEMS: usize = 100_000;
pub const MAX_PAGES: usize = MAX_ITEMS.div_ceil(PAGE_SIZE);
/// One successful ground pickup per player per completed simulation step.
pub const MAX_REMOVED: usize = 16;

const LAST_TICK: u64 = i64::MAX as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    PlayerId,
    Tick,
    Total,
    Offset,
    PageLength,
    Position,
    ItemKey,
    Instance,
    DuplicateId,
    DuplicateUuid,
    InlineItems,
    Staging,
    Previous,
    Removals,
}

/// Local metadata only. A staged state describes the *whole* baseline.
/// An adopted state describes the rows remaining after this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroundState {
    pub player_id: u32,
    /// Completed simulation tick, independent of calendar and input seq.
    pub tick: u64,
    pub total: usize,
}

impl GroundState {
    fn validate(self) -> Result<(), Error> {
        if !(1..=i32::MAX as u32).contains(&self.player_id) {
            return Err(Error::PlayerId);
        }
        if !(1..=LAST_TICK).contains(&self.tick) {
            return Err(Error::Tick);
        }
        if self.total > MAX_ITEMS {
            return Err(Error::Total);
        }
        Ok(())
    }
}

fn paged(total: usize) -> Result<(), Error> {
    if !(INLINE_LIMIT + 1..=MAX_ITEMS).contains(&total) {
        return Err(Error::Total);
    }
    Ok(())
}

fn page_len(state: GroundState, offset: usize) -> Result<usize, Error> {
    state.validate()?;
    paged(state.total)?;
    if offset >= state.total || !offset.is_multiple_of(PAGE_SIZE) {
        return Err(Error::Offset);
    }
    Ok(PAGE_SIZE.min(state.total - offset))
}

// Unknown saved IDs without instances are inert.
fn check_catalog_item(row: &GroundItem3d, catalog: &ItemRegistry) -> Result<(), Error> {
    let max = catalog.get(&row.item_id).and_then(|def| def.durability_max);
    match (row.instance, max) {
        (None, None) => Ok(()),
        (Some(tool), Some(limit)) if tool.durability <= limit => Ok(()),
        _ => Err(Error::Instance),
    }
}

fn check_rows(rows: &[GroundItem3d], catalog: Option<&ItemRegistry>) -> Result<(), Error> {
    let mut ids = HashSet::with_capacity(rows.len());
    let mut uuids = HashSet::new();
    for row in rows {
        if !valid_position(row.position) {
            return Err(Error::Position);
        }
        if row.item_id.len() > MAX_ITEM_KEY || !ItemRegistry::valid_saved_id(&row.item_id) {
            return Err(Error::ItemKey);
        }
        if !ids.insert(row.id) {
            return Err(Error::DuplicateId);
        }
        if let Some(tool) = row.instance {
            if tool.uuid == [0; 16] || tool.durability == 0 {
                return Err(Error::Instance);
            }
            if !uuids.insert(tool.uuid) {
                return Err(Error::DuplicateUuid);
            }
        }
        if let Some(items) = catalog {
            check_catalog_item(row, items)?;
        }
    }
    Ok(())
}

fn check_inline(rows: &[GroundItem3d], catalog: Option<&ItemRegistry>) -> Result<(), Error> {
    if rows.len() > INLINE_LIMIT {
        return Err(Error::InlineItems);
    }
    check_rows(rows, catalog)
}

fn page_rows(
    player_id: u32,
    tick: u64,
    source: &[GroundItem3d],
    offset: usize,
) -> Result<(GroundState, &[GroundItem3d]), Error> {
    let state = GroundState {
        player_id,
        tick,
        total: source.len(),
    };
    let len = page_len(state, offset)?;
    let rows = &source[offset..offset + len];
    check_rows(rows, None)?;
    Ok((state, rows))
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroundPage {
    pub state: GroundState,
    pub offset: usize,
    rows: Vec<GroundItem3d>,
}

impl GroundPage {
    /// Borrow the complete ordered source and copy only this page.
    pub fn from_slice(
        player_id: u32,
        tick: u64,
        source: &[GroundItem3d],
        offset: usize,
    ) -> Result<Self, Error> {
        let (state, rows) = page_rows(player_id, tick, source, offset)?;
        Ok(Self {
            state,
            offset,
            rows: rows.to_vec(),
        })
    }

    /// Build a page for this login from the complete ordered source.
    /// Check the entire page's structure before any catalog errors, as in
    /// from_slice followed by validate_for. The sender checks cross-page keys.
    pub fn from_slice_for(
        expected: GroundState,
        source: &[GroundItem3d],
        offset: usize,
        catalog: &ItemRegistry,
    ) -> Result<Self, Error> {
        let (state, rows) = page_rows(expected.player_id, expected.tick, source, offset)?;
        if state.total != expected.total {
            return Err(Error::Total);
        }
        for row in rows {
            check_catalog_item(row, catalog)?;
        }
        Ok(Self {
            state,
            offset,
            rows: rows.to_vec(),
        })
    }

    pub fn rows(&self) -> &[GroundItem3d] {
        &self.rows
    }

    pub fn into_rows(self) -> Vec<GroundItem3d> {
        self.rows
    }

    fn check(&self, catalog: Option<&ItemRegistry>) -> Result<(), Error> {
        if page_len(self.state, self.offset)? != self.rows.len() {
            return Err(Error::PageLength);
        }
        check_rows(&self.rows, catalog)
    }

    /// Use the connection's player ID and the first page's tick and total.
    /// Start at offset zero. The receiver checks uniqueness across pages
    /// before appending, and binds the complete set to the following world.
    pub fn validate_for(
        &self,
        expected: GroundState,
        next_offset: usize,
        catalog: &ItemRegistry,
    ) -> Result<(), Error> {
        if self.state.player_id != expected.player_id {
            return Err(Error::PlayerId);
        }
        if self.state.tick != expected.tick {
            return Err(Error::Tick);
        }
        if self.state.total != expected.total {
            return Err(Error::Total);
        }
        if self.offset != next_offset {
            return Err(Error::Offset);
        }
        self.check(Some(catalog))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroundUpdate {
    Inline,
    Paged {
        total: usize,
    },
    /// Preserve pickup order. IDs are opaque keys, never vector indices.
    Delta {
        base_tick: u64,
        before: usize,
        removed: Vec<u32>,
    },
}

impl GroundUpdate {
    fn validate(&self) -> Result<(), Error> {
        match self {
            Self::Inline => Ok(()),
            Self::Paged { total } => paged(*total),
            Self::Delta {
                base_tick,
                before,
                removed,
            } => {
                if !(1..LAST_TICK).contains(base_tick) {
                    return Err(Error::Tick);
                }
                paged(*before)?;
                if removed.len() > MAX_REMOVED {
                    return Err(Error::Removals);
                }
                for (index, id) in removed.iter().enumerate() {
                    if removed[..index].contains(id) {
                        return Err(Error::DuplicateId);
                    }
                }
                paged(before - removed.len())
            }
        }
    }

    /// Pass the connection ID, FrontierSnapshot.tick and Snapshot3d.items.
    /// Supply staged metadata only for a complete, checked set of pages.
    /// Reject incomplete pending pages before this call. Pass the last
    /// adopted state even after respawn, or None for the first world.
    /// Commit the returned state only after checking removal membership
    /// and the rest of the same authoritative frame.
    pub fn validate_for(
        &self,
        player_id: u32,
        tick: u64,
        inline: &[GroundItem3d],
        staged: Option<GroundState>,
        previous: Option<GroundState>,
        catalog: &ItemRegistry,
    ) -> Result<GroundState, Error> {
        self.validate()?;
        let total = match self {
            Self::Inline => inline.len(),
            Self::Paged { total } => *total,
            Self::Delta {
                before, removed, ..
            } => before - removed.len(),
        };
        let next = GroundState {
            player_id,
            tick,
            total,
        };
        next.validate()?;
        if !matches!(self, Self::Inline) && !inline.is_empty() {
            return Err(Error::InlineItems);
        }
        if staged != matches!(self, Self::Paged { .. }).then_some(next) {
            return Err(Error::Staging);
        }
        if let Some(prev) = previous {
            prev.validate()?;
            if prev.player_id != player_id || prev.tick + 1 != tick {
                return Err(Error::Previous);
            }
        }
        match self {
            Self::Inline => {
                check_inline(inline, Some(catalog))?;
                // Crossing the threshold still permits at most 16 pickups.
                // An empty vector cannot silently replace a large baseline.
                if let Some(prev) = previous {
                    if total > prev.total || prev.total - total > MAX_REMOVED {
                        return Err(Error::Removals);
                    }
                }
            }
            Self::Paged { .. } => {
                if previous.is_some() {
                    return Err(Error::Previous);
                }
            }
            Self::Delta {
                base_tick, before, ..
            } => {
                let base = GroundState {
                    player_id,
                    tick: *base_tick,
                    total: *before,
                };
                if previous != Some(base) {
                    return Err(Error::Previous);
                }
            }
        }
        Ok(next)
    }
}
