//! Ground inventory and per-recipient projection.
mod store;
pub(super) use store::GroundStore;

use super::VoxelWorld;
use exa_protocol::{
    frontier::ground::{
        Error, GroundPage, GroundState, GroundUpdate, INLINE_LIMIT, MAX_ITEMS, MAX_REMOVED,
        PAGE_SIZE,
    },
    GroundItem3d,
};
use std::collections::HashSet;

#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq)]
pub struct GroundFrame {
    pub pages: Vec<GroundPage>,
    pub update: GroundUpdate,
    pub inline: Vec<GroundItem3d>,
    pub next: GroundState,
}

impl VoxelWorld {
    /// Call after all actions under the same world borrow as World3d. Supply
    /// only this connection's last successfully queued state, across deaths
    /// and successors. Start with None on every login, including reconnects.
    /// Queue pages in order, then the matching world with update and inline.
    /// Adopt next only after the entire send succeeds. Disconnect on failure.
    ///
    /// Metadata cannot prove provenance or membership. After a checked
    /// baseline the sole online mutation is ownership::pickup. It preserves
    /// survivor order and supplies the actual removed ID. Insertions or edits
    /// would invalidate this scheme.
    pub fn ground_frame(
        &self,
        player_id: u32,
        previous: Option<GroundState>,
    ) -> Result<GroundFrame, Error> {
        let player = self.players.get(&player_id).ok_or(Error::PlayerId)?;
        if player.connection.tx.is_closed() {
            return Err(Error::PlayerId);
        }
        let total = self.ground.items().len();
        if total > MAX_ITEMS {
            return Err(Error::Total);
        }
        // Registration caps the world at 16 players. Each executes at most
        // one pickup per tick. Fail the projection rather than lose any ID.
        if self.ground.removed().len() > MAX_REMOVED
            || previous.is_some_and(|prev| prev.total != total + self.ground.removed().len())
        {
            return Err(Error::Removals);
        }
        let mut pages = Vec::new();
        let mut inline = Vec::new();
        let mut staged = None;
        let update = if total <= INLINE_LIMIT {
            inline = self.ground.items().to_vec();
            GroundUpdate::Inline
        } else if let Some(prev) = previous {
            GroundUpdate::Delta {
                base_tick: prev.tick,
                before: prev.total,
                removed: self.ground.removed().to_vec(),
            }
        } else {
            let state = GroundState {
                player_id,
                tick: self.tick,
                total,
            };
            pages = self.ground_pages(state)?;
            staged = Some(state);
            GroundUpdate::Paged { total }
        };
        let next = update.validate_for(
            player_id,
            self.tick,
            &inline,
            staged,
            previous,
            self.registry,
        )?;
        if player.connection.tx.is_closed() {
            return Err(Error::PlayerId);
        }
        Ok(GroundFrame {
            pages,
            update,
            inline,
            next,
        })
    }

    fn ground_pages(&self, state: GroundState) -> Result<Vec<GroundPage>, Error> {
        let mut pages = Vec::with_capacity(state.total.div_ceil(PAGE_SIZE));
        let mut ids = HashSet::with_capacity(state.total);
        let mut tools = HashSet::new();
        let mut offset = 0;
        while offset < state.total {
            let page =
                GroundPage::from_slice(state.player_id, state.tick, self.ground.items(), offset)?;
            page.validate_for(state, offset, self.registry)?;
            for row in page.rows() {
                if !ids.insert(row.id) {
                    return Err(Error::DuplicateId);
                }
                if row.instance.is_some_and(|tool| !tools.insert(tool.uuid)) {
                    return Err(Error::DuplicateUuid);
                }
            }
            offset += page.rows().len();
            pages.push(page);
        }
        Ok(pages)
    }
}
