//! One authenticated connection, one living generation. Keep the gaze check
//! and the joint roster/bag transaction in the same exclusive world call.
use super::survivors::{
    exchange::{Access, Recipient, Session},
    Identity,
};
use super::{GameMode, LifePhase, VoxelWorld};
use exa_protocol::community::{Action, Panel, Receipt, Request};
use exa_simulation::{
    distance,
    targeting::resident::{Sight, CONTACT_EPS, REACH},
};

#[cfg(test)]
mod tests;

impl VoxelWorld {
    pub(super) fn community_recipient(&self, id: u32) -> Option<Recipient> {
        let p = self.players.get(&id)?;
        if self.mode != GameMode::Survival
            || p.connection.tx.is_closed()
            || p.character.hp <= 0
            || p.life_phase() != LifePhase::Alive
        {
            return None;
        }
        let owner = self
            .frontier
            .roster
            .as_ref()?
            .check_life(p.profile.uuid?, p.character.life)
            .ok()?;
        Some(Recipient {
            player_id: id,
            owner,
        })
    }

    fn resident_hit(&self, id: u32, target: u32, yaw: f32, pitch: f32) -> Option<Identity> {
        let p = self.players.get(&id)?;
        if self.frontier.fleet.driven_by(id).is_some()
            || p.actions.open_container.is_some()
            || p.actions.rest.is_some()
            || p.actions.dressing.is_some()
            || p.actions.craft_action.is_some()
        {
            return None;
        }

        // A wire ID is only a key into the published roster. Reject distant
        // targets before collecting even the bounded neighborhood.
        let patrol = self.frontier.roster.as_ref()?.patrol(target)?;
        let facts = patrol.facts();
        if !(0.0..=REACH + CONTACT_EPS)
            .contains(&distance(p.character.body.position, facts.position))
        {
            return None;
        }
        let data = self.resident_local(target)?;
        let local = data.local(&self.terrain);
        if !patrol.can_interact(id, facts.identity, &local) {
            return None;
        }
        Sight::new(
            local.grid,
            facts.position,
            local.players,
            local.others,
            local.vehicles,
        )?
        .target_distance(id, yaw, pitch)?;
        Some(facts.identity)
    }

    /// Supply the current connection ID independently of the packet. Process
    /// against the panel actually issued, never a pre-refreshed quote.
    pub fn community_command(&mut self, id: u32, request: Request) {
        let Some(who) = self.community_recipient(id) else {
            return;
        };
        if request.validate().is_err()
            || request.player_id != id
            || request.generation != who.owner.generation()
            || self.players[&id]
                .actions
                .dialogue
                .as_ref()
                .and_then(|s| s.receipt(who))
                .is_some_and(|r| r.request_id >= request.request_id)
        {
            return;
        }
        let access = match request.action {
            Action::Close { .. } => Access::Denied, // Session checks the exact open key.
            action => self
                .resident_hit(id, action.id(), request.yaw, request.pitch)
                .map_or(Access::Denied, Access::Granted),
        };
        let p = self.players.get_mut(&id).expect("authenticated connection");
        let roster = self.frontier.roster.as_mut().expect("registered life");
        if p.actions.dialogue.is_none() {
            p.actions.dialogue = Session::new(who, roster);
        }
        let Some(session) = &mut p.actions.dialogue else {
            return;
        };
        if !session
            .handle(
                who,
                access,
                self.clock,
                roster,
                &mut p.character.inventory,
                request,
            )
            .is_some_and(|reply| reply.success)
        {
            return;
        }
        match request.action {
            Action::View { .. } => p.actions.garage.revoke(),
            Action::Close { .. } => {}
            Action::Trade { .. } | Action::Accept { .. } | Action::Deliver { .. } => {
                self.survival_dirty = true;
            }
        }
    }

    /// Refresh once before sending to this connection, after world movement
    /// and resident updates. Losing access requires an explicit new View.
    pub fn community_panel(&mut self, id: u32) -> Option<Panel> {
        let p = self.players.get(&id)?;
        let session = p.actions.dialogue.as_ref()?;
        let Some(who) = self.community_recipient(id) else {
            self.players
                .get_mut(&id)?
                .actions
                .dialogue
                .as_mut()?
                .revoke();
            return None;
        };
        let target = session.panel(who)?.key.id;
        let access = self
            .resident_hit(id, target, p.character.yaw, p.character.pitch)
            .map_or(Access::Denied, Access::Granted);
        self.players
            .get_mut(&id)?
            .actions
            .dialogue
            .as_mut()?
            .refresh(who, access, self.clock, self.frontier.roster.as_mut()?)
    }

    /// Private even when the panel is closed. Never include in public rows.
    pub fn community_receipt(&self, id: u32) -> Option<&Receipt> {
        let who = self.community_recipient(id)?;
        self.players
            .get(&id)?
            .actions
            .dialogue
            .as_ref()?
            .receipt(who)
    }
}
