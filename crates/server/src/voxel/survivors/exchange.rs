//! Ephemeral, recipient-only interaction state. Own exactly one Session per
//! survival connection and living generation. Drop on disconnect or retirement.
//! Drive Roster::advance independently, even when nobody has an open panel.
use super::{
    roster::{self, Roster},
    Identity,
};
use exa_model::relief::Character;
use exa_protocol::{community as wire, CharacterLife, PlayerInventory, WorldClock};
use exa_simulation::barter;
use settlement::Settlement;
use std::sync::atomic::{AtomicU64, Ordering};

mod settlement;
#[cfg(test)]
mod tests;

/// Taken from the authenticated connection and current player, never a packet.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Recipient {
    pub player_id: u32,
    pub owner: Character,
}

impl Recipient {
    fn living(self, roster: &Roster) -> bool {
        let life = CharacterLife {
            generation: self.owner.generation(),
            died_at: None,
        };
        roster.check_life(self.owner.uuid(), life) == Ok(self.owner)
    }
}

/// Recompute for this one operation under exclusive world access. Require a
/// living, available player and confirm the target with Patrol::targeted_by
/// on fresh local data. A greeting alone is insufficient.
#[derive(Clone, Copy)]
pub enum Access {
    Denied,
    Granted(Identity),
}

impl Access {
    fn allows(self, roster: &Roster, id: u32) -> bool {
        matches!(self, Self::Granted(target) if target.network_id == id
            && roster.patrol(id).is_some_and(|p| p.facts().identity == target))
    }
}

struct Quote {
    real: roster::Panel,
    view: wire::Panel,
}

// Never recycle a key on reconnect, even if the player ID and life are reused.
// This counter supplies uniqueness only. The connection is the authority.
static LAST_TOKEN: AtomicU64 = AtomicU64::new(0);

fn issue(counter: &AtomicU64) -> Option<u64> {
    counter
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
            (last < i64::MAX as u64).then(|| last + 1)
        })
        .ok()
        .map(|last| last + 1)
}

impl Quote {
    // A tick alone preserves the quote. A change in either faction's score
    // may come from another resident without changing this ledger's revision.
    fn still_valid(&self, real: &roster::Panel) -> bool {
        self.real.identity == real.identity
            && self.real.revision == real.revision
            && self.real.actor == real.actor
    }

    fn display(real: roster::Panel, previous: Option<&Self>) -> Option<Self> {
        let token = previous
            .filter(|old| old.still_valid(&real))
            .map(|old| old.view.key.token)
            .or_else(|| issue(&LAST_TOKEN))?;
        let key = wire::PanelKey {
            id: real.identity.network_id,
            revision: real.revision,
            token,
        };
        let view = wire::Panel::from_ledger(key, real.ledger, real.actor).ok()?;
        Some(Self { real, view })
    }
}

pub struct Session {
    recipient: Recipient,
    open: Option<Quote>,
    // Also the high-water mark, including the last rejected genuine request.
    latest: Option<wire::Receipt>,
}

const STALE: &str = "面板已失效，请确认最新报价";
const DENIED: &str = "当前无法与该居民互动";
type Outcome = Result<&'static str, &'static str>;

impl Session {
    pub fn new(recipient: Recipient, roster: &Roster) -> Option<Self> {
        ((1..=i32::MAX as u32).contains(&recipient.player_id) && recipient.living(roster))
            .then_some(Self {
                recipient,
                open: None,
                latest: None,
            })
    }

    /// Last displayed snapshot. Refresh access and facts before publishing.
    pub fn panel(&self, current: Recipient) -> Option<wire::Panel> {
        self.open
            .as_ref()
            .filter(|_| current == self.recipient)
            .map(|o| o.view)
    }

    pub fn receipt(&self, current: Recipient) -> Option<&wire::Receipt> {
        self.latest.as_ref().filter(|_| current == self.recipient)
    }

    /// Server-side loss of access. Never clears the replay barrier.
    pub fn revoke(&mut self) {
        self.open = None;
    }

    /// Does not reopen a closed panel or act as a new request.
    pub fn refresh(
        &mut self,
        current: Recipient,
        access: Access,
        clock: WorldClock,
        roster: &mut Roster,
    ) -> Option<wire::Panel> {
        let id = self.panel(current)?.key.id;
        if !current.living(roster) || !access.allows(roster, id) {
            self.revoke();
            return None;
        }
        self.update(id, clock, roster)
    }

    fn update(&mut self, id: u32, clock: WorldClock, roster: &mut Roster) -> Option<wire::Panel> {
        let old = self.open.take();
        let real = roster.panel(clock, id, self.recipient.owner).ok()?;
        self.open = Quote::display(real, old.as_ref());
        self.panel(self.recipient)
    }

    // Only genuine, new requests advance the watermark, even on rejection.
    fn admits(&self, current: Recipient, roster: &Roster, request: &wire::Request) -> bool {
        current == self.recipient
            && request.validate().is_ok()
            && request.player_id == current.player_id
            && request.generation == current.owner.generation()
            && self
                .latest
                .as_ref()
                .is_none_or(|last| request.request_id > last.request_id)
            && current.living(roster)
    }

    /// Call synchronously with the current connection's real bag. No callbacks,
    /// player lookups or yields between access verification and installation.
    /// None means ignored, leaving even the previous private receipt intact.
    pub fn handle(
        &mut self,
        current: Recipient,
        access: Access,
        clock: WorldClock,
        roster: &mut Roster,
        bag: &mut PlayerInventory,
        request: wire::Request,
    ) -> Option<&wire::Receipt> {
        if !self.admits(current, roster, &request) {
            return None;
        }
        let outcome = self.process(access, clock, roster, bag, request.action);
        let receipt = wire::Receipt {
            player_id: current.player_id,
            generation: current.owner.generation(),
            request_id: request.request_id,
            id: request.action.id(),
            success: outcome.is_ok(),
            message: outcome.unwrap_or_else(|reason| reason).into(),
        };
        Some(self.latest.insert(receipt))
    }

    fn process(
        &mut self,
        access: Access,
        clock: WorldClock,
        roster: &mut Roster,
        bag: &mut PlayerInventory,
        action: wire::Action,
    ) -> Outcome {
        use wire::Action;

        let id = action.id();
        let open = self.open.as_ref().filter(|quote| quote.view.key.id == id);
        let (key, settlement) = match action {
            Action::Close { panel } => {
                // Closing needs the exact key but no longer requires line of sight.
                if open.is_none_or(|quote| quote.view.key != panel) {
                    return Err(STALE);
                }
                self.revoke();
                return Ok("已关闭居民面板");
            }
            _ if !access.allows(roster, id) => {
                if open.is_some() {
                    self.revoke();
                }
                return Err(DENIED);
            }
            Action::View { .. } => {
                // Every explicit view starts a new interaction, even at the same target.
                self.revoke();
                return self
                    .update(id, clock, roster)
                    .map(|_| "已查看居民物资")
                    .ok_or("暂时无法显示居民面板");
            }
            Action::Accept { panel, serial } => (panel, Settlement::Accept(serial)),
            Action::Trade {
                panel,
                offer,
                expected_inventory_revision,
            } => (
                panel,
                Settlement::Barter(barter::Request {
                    choice: barter::Choice::Trade(offer.into()),
                    expected_revision: expected_inventory_revision,
                }),
            ),
            Action::Deliver {
                panel,
                serial,
                expected_inventory_revision,
            } => (
                panel,
                Settlement::Barter(barter::Request {
                    choice: barter::Choice::Deliver { serial },
                    expected_revision: expected_inventory_revision,
                }),
            ),
        };

        // A request for some other resident must leave the open quote alone.
        // Check the displayed facts before refreshing, even if only scores changed.
        let quote = open.ok_or(STALE)?;
        let outcome = if key == quote.view.key {
            settlement.commit(roster, clock, self.recipient.owner, quote.real, bag)
        } else {
            Err(STALE)
        };
        // Calendar changes survive rejection. A display failure closes the
        // panel but cannot turn a committed success into a failed transaction.
        let _ = self.update(id, clock, roster);
        outcome
    }
}
