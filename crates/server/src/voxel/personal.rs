//! Per-connection, per-life private reads. The caller authenticates the
//! connection independently and supplies its already validated public scene.
use super::{
    survivors::{exchange::Recipient, roster},
    GameMode, LifePhase, VoxelWorld,
};
use anyhow::{anyhow, ensure, Context, Result};
use exa_protocol::{
    community::Scores,
    frontier::{
        private::{
            PageRequest, PrivateSnapshot, Selection, TrackingPage, MAX_TRACKING_TOTAL,
            TRACKING_PAGE_SIZE,
        },
        PublicScene,
    },
};

#[cfg(test)]
mod tests;

const _: () = assert!(TRACKING_PAGE_SIZE == roster::TRACKING_PAGE_SIZE);
const _: () = assert!(MAX_TRACKING_TOTAL as usize == crate::entity_data::MAX_ENTITIES);

impl VoxelWorld {
    // Guests, closed peers and life transitions are normal. A living profile
    // without its exact roster binding is a world error, even on an empty page.
    fn private_recipient(&self, id: u32) -> Result<Option<Recipient>> {
        if let Some(who) = self.community_recipient(id) {
            return Ok(Some(who));
        }
        if self.mode == GameMode::Survival
            && self.players.get(&id).is_some_and(|p| {
                p.profile.uuid.is_some()
                    && !p.connection.tx.is_closed()
                    && p.character.hp > 0
                    && p.life_phase() == LifePhase::Alive
            })
        {
            anyhow::bail!("missing or inconsistent roster binding for player {id}");
        }
        Ok(None)
    }

    /// Invalid and late packets are inert. Only the most recent accepted
    /// request is retained, including None for an explicit return to page one.
    pub fn tracking_request(&mut self, id: u32, request: PageRequest) -> Result<()> {
        let Some(who) = self.private_recipient(id)? else {
            return Ok(());
        };
        if request.validate_for(id, who.owner.generation()).is_err() {
            return Ok(());
        }
        let p = self
            .players
            .get_mut(&id)
            .context("missing tracking recipient")?;
        if !p.connection.tx.is_closed()
            && p.actions
                .tracking
                .is_none_or(|old| request.request_id > old.request_id)
        {
            p.actions.tracking = Some(request);
        }
        Ok(())
    }

    /// After calendar settlement, movement, deaths and patrols, before
    /// sending this recipient's frame. Discard the whole frame on error.
    /// Never share this result between connections or reuse it next tick.
    pub fn private_snapshot(
        &mut self,
        id: u32,
        scene: &PublicScene,
    ) -> Result<Option<PrivateSnapshot>> {
        let Some(who) = self.private_recipient(id)? else {
            return Ok(None);
        };
        let p = self.players.get(&id).context("missing private recipient")?;
        let login = p.profile.uuid.context("missing login UUID")?;
        let generation = p.character.life.generation;
        // The world installs a session only when handling a genuine request.
        // A retained session must have a receipt for this exact recipient.
        let receipt = p
            .actions
            .dialogue
            .as_ref()
            .map(|session| {
                session
                    .receipt(who)
                    .cloned()
                    .context("private dialogue recipient mismatch")
            })
            .transpose()?;
        let (request_id, after) = match p.actions.tracking {
            Some(r) => {
                r.validate_for(id, generation)
                    .map_err(|e| anyhow!("stored page request: {e:?}"))?;
                (r.request_id, r.after)
            }
            None => (0, None),
        };

        // Check the calendar *before* refreshing any lazy panel. A snapshot
        // must never catch up a missed roster step or charge a default.
        let roster = self
            .frontier
            .roster
            .as_ref()
            .context("missing survival roster")?;
        let page = roster
            .tracking_page(self.clock, login, who.owner, after, None)
            .map_err(|e| anyhow!("tracking page for player {id}: {e:?}"))?;
        let total = u32::try_from(page.total).context("tracking count overflow")?;
        ensure!(
            total <= MAX_TRACKING_TOTAL,
            "tracking count exceeds protocol limit"
        );

        // Refresh both, even when one is open. Each access check revokes
        // stale selections without erasing its independent receipt.
        let panel = self.community_panel(id);
        let cargo = self.vehicle_cargo(id);
        let selection = match (panel, cargo) {
            (Some(_), Some(_)) => anyhow::bail!("two private selections for player {id}"),
            (Some(panel), None) => Some(Selection::Resident(panel)),
            (None, Some(cargo)) => Some(Selection::Vehicle(Box::new(cargo))),
            (None, None) => None,
        };
        let roster = self
            .frontier
            .roster
            .as_ref()
            .context("missing survival roster")?;
        // A selected resident may be outside this page or have no claim.
        // In that case the protocol has no tracking position to compare.
        if let Some(Selection::Resident(panel)) = &selection {
            let target = panel.key.id;
            let patrol = roster.patrol(target).context("missing selected resident")?;
            ensure!(
                scene
                    .resident(target)
                    .is_some_and(|row| row.position == patrol.facts().position),
                "selected resident position mismatch for player {id}"
            );
        }
        let standing = roster
            .standing(who.owner)
            .context("missing recipient standing")?;
        ensure!(
            page.scores == Scores::from(standing),
            "standing changed during private read"
        );
        let snapshot = PrivateSnapshot {
            player_id: id,
            generation,
            elapsed_ticks: page.tick,
            scores: page.scores,
            tracking: TrackingPage {
                request_id,
                after,
                total,
                rows: page.rows,
                next_after: page.next_after,
            },
            selection,
            receipt,
            vehicle_result: self.vehicle_result(id).cloned(),
        };
        snapshot
            .validate_for(
                id,
                generation,
                self.clock.elapsed_ticks(),
                scene,
                self.registry,
            )
            .map_err(|e| anyhow!("private snapshot for player {id}: {e:?}"))?;
        let recipient = self.players.get(&id).context("missing private recipient")?;
        Ok((!recipient.connection.tx.is_closed()).then_some(snapshot))
    }
}
