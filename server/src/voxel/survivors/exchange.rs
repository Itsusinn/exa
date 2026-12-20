//! Ephemeral, recipient-only interaction state. Own exactly one Session per
//! survival connection and living generation. Drop on disconnect or retirement.
//! Drive Roster::advance independently, even when nobody has an open panel.
use super::{
    roster::{self, Roster},
    Identity,
};
use exa_model::{
    community::TradeError,
    relief::{self, Character},
};
use exa_protocol::{community as wire, CharacterLife, PlayerInventory, WorldClock};
use exa_simulation::{barter, crafting::CraftError};
use std::sync::atomic::{AtomicU64, Ordering};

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
/// living, available player, current nearby target, aim, range, unobstructed
/// terrain and Patrol::can_interact with fresh Local. Greeting alone is insufficient.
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

struct Open {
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

impl Open {
    fn display(real: roster::Panel, previous: Option<&Self>) -> Option<Self> {
        let token = match previous {
            Some(old)
                if old.real.identity == real.identity
                    && old.real.revision == real.revision
                    && old.real.actor == real.actor =>
            {
                old.view.key.token
            }
            _ => issue(&LAST_TOKEN)?,
        };
        // Roster increments revision for every ledger change except tick.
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
    open: Option<Open>,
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
        self.open = Open::display(real, old.as_ref());
        self.panel(self.recipient)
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
        if current != self.recipient
            || request.validate().is_err()
            || request.player_id != current.player_id
            || request.generation != current.owner.generation()
            || self
                .latest
                .as_ref()
                .is_some_and(|r| request.request_id <= r.request_id)
            || !current.living(roster)
        {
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
        let id = action.id();
        if let wire::Action::Close { panel } = action {
            if self.open.as_ref().is_some_and(|o| o.view.key == panel) {
                self.revoke();
                return Ok("已关闭居民面板");
            }
            return Err(STALE);
        }
        if !access.allows(roster, id) {
            if self.open.as_ref().is_some_and(|o| o.view.key.id == id) {
                self.revoke();
            }
            return Err(DENIED);
        }
        if matches!(action, wire::Action::View { .. }) {
            // Explicit View starts a new interaction, even at the same target.
            // Ordinary tick updates use refresh and can keep the existing key.
            self.revoke();
            return self
                .update(id, clock, roster)
                .map(|_| "已查看居民物资")
                .ok_or("暂时无法显示居民面板");
        }

        let open = self.open.as_ref().ok_or(STALE)?;
        if open.view.key.id != id {
            return Err(STALE);
        }
        // Never refresh before prepare. A mismatch (even just a score change
        // from a different resident) must invalidate the displayed quote.
        let outcome = if action.expected_panel() == Some(open.view.key) {
            settle(roster, clock, self.recipient.owner, open.real, bag, action)
        } else {
            Err(STALE)
        };
        // Calendar changes survive rejection. A display failure closes the
        // panel but cannot turn a committed success into a failed transaction.
        let _ = self.update(id, clock, roster);
        outcome
    }
}

fn settle(
    roster: &mut Roster,
    clock: WorldClock,
    owner: Character,
    expected: roster::Panel,
    bag: &mut PlayerInventory,
    action: wire::Action,
) -> Outcome {
    use wire::Action;
    let (change, request, success) = match action {
        Action::Accept { serial, .. } => {
            let claim = roster
                .prepare(clock, owner, expected, roster::Action::Accept(serial))
                .map_err(roster_error)?;
            roster.commit(clock, owner, claim).map_err(roster_error)?;
            return Ok("已接下求援委托");
        }
        Action::Trade {
            offer,
            expected_inventory_revision,
            ..
        } => (
            roster::Action::Trade(offer.into()),
            barter::Request {
                choice: barter::Choice::Trade(offer.into()),
                expected_revision: expected_inventory_revision,
            },
            "易货成功",
        ),
        Action::Deliver {
            serial,
            expected_inventory_revision,
            ..
        } => (
            roster::Action::Deliver(serial),
            barter::Request {
                choice: barter::Choice::Deliver { serial },
                expected_revision: expected_inventory_revision,
            },
            "交付成功，奖励已入包",
        ),
        Action::View { .. } | Action::Close { .. } => return Err(STALE),
    };
    let prepared = roster
        .prepare(clock, owner, expected, change)
        .map_err(roster_error)?;
    let source = prepared.source();
    let items = crate::items::registry().map_err(|_| "物品目录不可用")?;
    let candidate = request
        .apply(
            source.ledger.fields().tick,
            source.ledger,
            source.actor,
            bag,
            items,
        )
        .map_err(bag_error)?;
    if prepared.deal() != Some(candidate.deal) || prepared.standing_after() != candidate.standing {
        return Err("结算核对失败");
    }
    roster
        .commit(clock, owner, prepared)
        .map_err(roster_error)?;
    *bag = candidate.inventory;
    Ok(success)
}

fn roster_error(error: roster::Error) -> &'static str {
    match error {
        roster::Error::Stale => STALE,
        roster::Error::InvalidLife => "角色已失效",
        roster::Error::Relief(reason) => relief_error(reason),
        _ => "居民账本暂不可用",
    }
}

fn relief_error(error: relief::Error) -> &'static str {
    use relief::Error;
    match error {
        Error::StaleRequest => "委托已失效",
        Error::AlreadyClaimed => "委托已被接取",
        Error::NotClaimed => "请先接取委托",
        Error::WrongOwner => "该委托由他人接取",
        Error::Reserved => "余货已预留给求援委托",
        Error::Trade(TradeError::TrustRequired) => "信任不足，无法使用优惠",
        Error::Trade(TradeError::Insufficient(_)) => "居民货物不足",
        Error::Trade(TradeError::Full(_)) => "居民无法再收货",
        _ => "委托或报价异常",
    }
}

fn bag_error(error: barter::Error) -> &'static str {
    match error {
        barter::Error::Shortfall { .. } => "随身物资不足",
        barter::Error::Relief(reason) => relief_error(reason),
        barter::Error::Inventory(CraftError::RevisionMismatch) => "背包已变化，请重新确认",
        barter::Error::Inventory(CraftError::NoSpace) => "背包空间不足",
        barter::Error::Inventory(CraftError::RevisionExhausted) => "背包修订已达上限",
        _ => "物品或背包异常",
    }
}
