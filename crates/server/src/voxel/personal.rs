//! Per-connection, per-life private reads. The caller authenticates the
//! connection independently and supplies its already validated public scene.
use super::{
    survivors::{exchange::Recipient, roster::Roster},
    GameMode, LifePhase, Player, VoxelWorld,
};
use anyhow::{anyhow, ensure, Context, Result};
use exa_protocol::{
    community::{Receipt, Scores},
    frontier::{
        private::{PageRequest, PrivateSnapshot, Selection, TrackingPage, MAX_TRACKING_TOTAL},
        PublicScene,
    },
};

#[cfg(test)]
mod tests;

const _: () = assert!(MAX_TRACKING_TOTAL as usize == crate::entity_data::MAX_ENTITIES);

// Only the live page and its owner cross the mutable access checks. The
// sessions keep their receipts, including when a panel is revoked.
struct Prepared {
    who: Recipient,
    elapsed_ticks: u64,
    scores: Scores,
    tracking: TrackingPage,
}

impl Player {
    // Guests, closed peers and life transitions are normal. A living profile
    // without its exact roster binding is a world error, even on an empty page.
    fn private_recipient(
        &self,
        id: u32,
        mode: GameMode,
        roster: Option<&Roster>,
    ) -> Result<Option<Recipient>> {
        let Some(login) = self.profile.uuid else {
            return Ok(None);
        };
        if mode != GameMode::Survival
            || self.connection.tx.is_closed()
            || self.character.hp <= 0
            || self.life_phase() != LifePhase::Alive
        {
            return Ok(None);
        }
        let owner = roster
            .and_then(|r| r.check_life(login, self.character.life).ok())
            .with_context(|| format!("missing or inconsistent roster binding for player {id}"))?;
        Ok(Some(Recipient {
            player_id: id,
            owner,
        }))
    }

    // A retained session must have a receipt for this exact recipient.
    fn private_receipt(&self, who: Recipient) -> Result<Option<&Receipt>> {
        self.actions
            .dialogue
            .as_ref()
            .map(|session| {
                session
                    .receipt(who)
                    .context("private dialogue recipient mismatch")
            })
            .transpose()
    }
}

impl VoxelWorld {
    /// Invalid and late packets are inert. Only the most recent accepted
    /// request is retained, including None for an explicit return to page one.
    pub fn tracking_request(&mut self, id: u32, request: PageRequest) -> Result<()> {
        let Some(p) = self.players.get_mut(&id) else {
            return Ok(());
        };
        let Some(who) = p.private_recipient(id, self.mode, self.frontier.roster.as_ref())? else {
            return Ok(());
        };
        if request.validate_for(id, who.owner.generation()).is_err() {
            return Ok(());
        }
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
        let Some(prepared) = self.prepare_private(id)? else {
            return Ok(None);
        };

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
        self.finish_private(prepared, selection, scene)
    }

    fn prepare_private(&self, id: u32) -> Result<Option<Prepared>> {
        let Some(p) = self.players.get(&id) else {
            return Ok(None);
        };
        let roster = self.frontier.roster.as_ref();
        let Some(who) = p.private_recipient(id, self.mode, roster)? else {
            return Ok(None);
        };
        let login = p.profile.uuid.context("missing login UUID")?;
        let generation = p.character.life.generation;
        p.private_receipt(who)?;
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
        let page = roster
            .context("missing survival roster")?
            .tracking_page(self.clock, login, who.owner, after, None)
            .map_err(|e| anyhow!("tracking page for player {id}: {e:?}"))?;
        let total = u32::try_from(page.total).context("tracking count overflow")?;
        ensure!(
            total <= MAX_TRACKING_TOTAL,
            "tracking count exceeds protocol limit"
        );

        Ok(Some(Prepared {
            who,
            elapsed_ticks: page.tick,
            scores: page.scores,
            tracking: TrackingPage {
                request_id,
                after,
                total,
                rows: page.rows,
                next_after: page.next_after,
            },
        }))
    }

    fn finish_private(
        &self,
        prepared: Prepared,
        selection: Option<Selection>,
        scene: &PublicScene,
    ) -> Result<Option<PrivateSnapshot>> {
        let who = prepared.who;
        let id = who.player_id;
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
            prepared.scores == Scores::from(standing),
            "standing changed during private read"
        );
        let p = self.players.get(&id).context("missing private recipient")?;
        let receipt = p.private_receipt(who)?;
        // A peer may close during refresh. Still reject a stale projection
        // before discarding it, without copying replies for a closed peer.
        let (receipt, vehicle_result) = if p.connection.tx.is_closed() {
            (None, None)
        } else {
            (receipt.cloned(), self.vehicle_result(id).cloned())
        };
        let snapshot = PrivateSnapshot {
            player_id: id,
            generation: who.owner.generation(),
            elapsed_ticks: prepared.elapsed_ticks,
            scores: prepared.scores,
            tracking: prepared.tracking,
            selection,
            receipt,
            vehicle_result,
        };
        snapshot
            .validate_for(
                id,
                p.character.life.generation,
                self.clock.elapsed_ticks(),
                scene,
                self.registry,
            )
            .map_err(|e| anyhow!("private snapshot for player {id}: {e:?}"))?;
        Ok((!p.connection.tx.is_closed()).then_some(snapshot))
    }
}
