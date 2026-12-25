//! One authoritative ledger per stable survivor NPC. Advance it to the current
//! WorldClock tick before any action. A request key is (NPC identity, serial).
//! Never recreate a ledger on visibility changes, disconnect or reload.
//!
//! All results are candidates. Recheck the source snapshots and commit them
//! with the matching character's inventory/reputation in one world transaction.
//! In particular, settle time independently of any subsequent rejected action.

use crate::community::{AidOutcome, Bundle, Offer, Reputation, Stock, Terms, TradeError};
use crate::time::TICKS_PER_SECOND;
use std::num::NonZeroU32;

mod schedule;
#[cfg(test)]
mod tests;

pub const OFFER_TICKS: u64 = 90 * TICKS_PER_SECOND;
pub const DELIVERY_TICKS: u64 = 480 * TICKS_PER_SECOND;
pub const COOLDOWN_TICKS: u64 = 30 * TICKS_PER_SECOND;
pub const SUPPLY_TICKS: u64 = OFFER_TICKS + COOLDOWN_TICKS;
/// Leave room for all derived deadlines, including the next caravan.
pub const MAX_TICK: u64 = u64::MAX - OFFER_TICKS - DELIVERY_TICKS - SUPPLY_TICKS;
const TARGET: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Character {
    uuid: [u8; 16],
    generation: NonZeroU32,
}

impl Character {
    pub fn new(uuid: [u8; 16], generation: u32) -> Option<Self> {
        (uuid != [0; 16]).then_some(Self {
            uuid,
            generation: NonZeroU32::new(generation)?,
        })
    }

    pub fn uuid(self) -> [u8; 16] {
        self.uuid
    }

    pub fn generation(self) -> u32 {
        self.generation.get()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Claim {
    pub owner: Character,
    pub accepted_at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub opened_at: u64,
    /// One unit of the local specialty reserved per missing relief unit.
    pub quantity: NonZeroU32,
    pub claim: Option<Claim>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Waiting { ready_at: u64 },
    Active(Request),
}

/// Persistence adapter input. Decode stock with Stock::from_fields and owner
/// with Character::new. Reject unknown tags, missing or extraneous payloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fields {
    pub stock: Stock,
    pub created_at: u64,
    pub tick: u64,
    /// Last issued, retained through cooldown. Zero only before first issue.
    pub serial: u64,
    pub phase: Phase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Relief(Fields);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidTime,
    InvalidState,
    StaleRequest,
    AlreadyClaimed,
    NotClaimed,
    WrongOwner,
    Reserved,
    Trade(TradeError),
}

impl From<TradeError> for Error {
    fn from(error: TradeError) -> Self {
        Self::Trade(error)
    }
}

/// Debit and credit the player's bag using these exact terms, or discard all
/// candidates. Do not publish a delivery's reputation independently of this.
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deal {
    pub after: Relief,
    pub terms: Terms,
}

#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing {
    pub owner: Character,
    pub reputation: Reputation,
}

#[must_use]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Supply {
    pub arrivals: u64,
    pub relief_used: u32,
    pub specialty_added: u32,
    pub planks_exported: u32,
    pub berries_exported: u32,
}

#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Update {
    pub after: Relief,
    pub supply: Supply,
    pub unclaimed_expirations: u64,
    /// Exactly one pre-existing claim can time out. The source serial identifies it.
    pub default: Option<Standing>,
}

impl Relief {
    /// Only for an NPC entering the world for the first time.
    pub fn new(stock: Stock, now: u64) -> Result<Self, Error> {
        let initial = Self(Fields {
            stock,
            created_at: now,
            tick: now,
            serial: 0,
            phase: Phase::Waiting { ready_at: now },
        });
        Ok(initial.advance(now, None)?.after)
    }

    pub fn fields(self) -> Fields {
        self.0
    }

    /// Resident saves and panels assume a funded offer at creation. The last
    /// possible acceptance is one tick before offer expiry. Bound the close,
    /// even if the ledger was left waiting long past its cooldown. Generic
    /// ledgers with custom stock may first issue much later.
    pub fn check_resident_cooldown(self) -> Result<(), Error> {
        if let (1, Phase::Waiting { ready_at }) = (self.0.serial, self.0.phase) {
            let elapsed = ready_at
                .checked_sub(COOLDOWN_TICKS)
                .and_then(|closed_at| closed_at.checked_sub(self.0.created_at))
                .ok_or(Error::InvalidState)?;
            if elapsed >= OFFER_TICKS + DELIVERY_TICKS {
                return Err(Error::InvalidState);
            }
        }
        Ok(())
    }

    pub fn request(self) -> Option<Request> {
        match self.0.phase {
            Phase::Active(request) => Some(request),
            Phase::Waiting { .. } => None,
        }
    }

    /// Exclusive. This is safe on validated ledgers, including near MAX_TICK.
    pub fn deadline(self) -> Option<u64> {
        self.request().map(|request| match request.claim {
            None => request.opened_at + OFFER_TICKS,
            Some(claim) => claim.accepted_at + DELIVERY_TICKS,
        })
    }

    pub fn terms(self) -> Option<Terms> {
        let q = self.request()?.quantity;
        Some(self.0.stock.preview_aid(q, q).ok()?.terms)
    }

    fn at(self, now: u64) -> Result<(), Error> {
        if self.0.tick != now {
            return Err(Error::InvalidTime);
        }
        Ok(())
    }

    fn current(self, now: u64, serial: u64) -> Result<Request, Error> {
        self.at(now)?;
        self.request()
            .filter(|_| serial == self.0.serial)
            .ok_or(Error::StaleRequest)
    }

    pub fn accept(mut self, now: u64, serial: u64, owner: Character) -> Result<Self, Error> {
        let mut request = self.current(now, serial)?;
        if request.claim.is_some() {
            return Err(Error::AlreadyClaimed);
        }
        request.claim = Some(Claim {
            owner,
            accepted_at: now,
        });
        self.0.phase = Phase::Active(request);
        Ok(self)
    }

    /// C4 must use this entry for both offers, even while nobody has claimed
    /// the request. Reserved goods stay in the NPC stack until settlement.
    pub fn preview_trade(
        mut self,
        now: u64,
        offer: Offer,
        reputation: Reputation,
    ) -> Result<Deal, Error> {
        self.at(now)?;
        let trade = self.0.stock.preview_trade(offer, reputation)?;
        let remaining = trade.stock_after.count(trade.terms.player_receives.good);
        if self.request().is_some_and(|r| remaining < r.quantity.get()) {
            return Err(Error::Reserved);
        }
        self.0.stock = trade.stock_after;
        Ok(Deal {
            after: self,
            terms: trade.terms,
        })
    }

    fn owned(self, now: u64, serial: u64, owner: Character) -> Result<Request, Error> {
        let request = self.current(now, serial)?;
        if request.claim.ok_or(Error::NotClaimed)?.owner != owner {
            return Err(Error::WrongOwner);
        }
        Ok(request)
    }

    fn close(&mut self) {
        self.0.phase = Phase::Waiting {
            ready_at: self.0.tick + COOLDOWN_TICKS,
        };
    }

    pub fn preview_delivery(
        mut self,
        now: u64,
        serial: u64,
        actor: Standing,
    ) -> Result<(Deal, Standing), Error> {
        let q = self.owned(now, serial, actor.owner)?.quantity;
        let exchange = self.0.stock.preview_aid(q, q)?;
        self.0.stock = exchange.stock_after;
        self.close();
        let reputation = actor
            .reputation
            .after_aid(self.0.stock.faction(), AidOutcome::Delivered);
        Ok((
            Deal {
                after: self,
                terms: exchange.terms,
            },
            Standing {
                reputation,
                ..actor
            },
        ))
    }

    /// On permanent death settle immediately against the retiring generation,
    /// before installing a successor. Never call this for a disconnected player.
    /// A broken promise costs one reserved unit for emergency outside help.
    pub fn preview_death(
        mut self,
        now: u64,
        serial: u64,
        actor: Standing,
    ) -> Result<(Self, Standing), Error> {
        self.owned(now, serial, actor.owner)?;
        let standing = self.default_claim(actor)?;
        Ok((self, standing))
    }

    fn default_claim(&mut self, actor: Standing) -> Result<Standing, Error> {
        let faction = self.0.stock.faction();
        self.0.stock = self.0.stock.consumed(Bundle {
            good: faction.specialty(),
            quantity: NonZeroU32::MIN,
        })?;
        self.close();
        Ok(Standing {
            reputation: actor.reputation.after_aid(faction, AidOutcome::Defaulted),
            ..actor
        })
    }
}
