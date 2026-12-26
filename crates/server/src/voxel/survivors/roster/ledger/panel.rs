use super::*;
use exa_model::{community::Offer, relief::Deal};

/// A personalised view. Patrol movement and the passage of time alone do
/// not change revision. Serial comes from ledger.fields().serial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    pub identity: Identity,
    pub revision: u64,
    pub ledger: Relief,
    pub actor: Standing,
}

impl Panel {
    /// A displayed quote may predate a tick-only refresh. A prepared deal
    /// instead requires exact equality with its refreshed source at commit.
    fn still_offers(&self, displayed: &Self) -> bool {
        self.identity == displayed.identity
            && self.revision == displayed.revision
            && self.actor == displayed.actor
            && displayed.ledger.fields().tick <= self.ledger.fields().tick
            && !changed(displayed.ledger, self.ledger)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Accept(u64),
    Deliver(u64),
    Trade(Offer),
}

/// Only the roster can construct this. C4 may stage a bag using deal(), but
/// must recheck eligibility, range, bag and session before the final commit.
#[derive(Debug)]
#[must_use]
pub struct Prepared {
    source: Panel,
    after: Relief,
    actor: Standing,
    deal: Option<Deal>,
}

impl Prepared {
    /// The refreshed inputs for the independent C4 bag calculation.
    pub fn source(&self) -> Panel {
        self.source
    }

    pub fn deal(&self) -> Option<Deal> {
        self.deal
    }

    pub fn standing_after(&self) -> Standing {
        self.actor
    }
}

impl Roster {
    /// Always settle time first. Even a rejected stale action leaves these
    /// independent world events committed.
    pub fn panel(&mut self, clock: WorldClock, id: u32, owner: Character) -> Result<Panel, Error> {
        self.advance(clock)?;
        let entry = self.read(id).ok_or(Error::Stale)?;
        let claimant = claim(entry.ledger)
            .map(|(who, _)| self.living(who))
            .transpose()?;
        let update = entry.ledger.advance(self.now, claimant)?;
        let change = entry.stage(id, update.after)?;
        let revision = change.revision;
        if entry.ledger != update.after {
            self.publish(change);
        }
        if let Some(actor) = update.default {
            self.publish_standing(actor);
        }
        Ok(Panel {
            identity: entry.patrol.facts().identity,
            revision,
            ledger: update.after,
            actor: self.living(owner)?,
        })
    }

    /// Pass the previous server view and the authenticated current owner.
    /// Elapsed time alone is harmless here. Always price against fresh A3 facts.
    pub fn prepare(
        &mut self,
        clock: WorldClock,
        owner: Character,
        expected: Panel,
        action: Action,
    ) -> Result<Prepared, Error> {
        let source = self.panel(clock, expected.identity.network_id, owner)?;
        if !source.still_offers(&expected) {
            return Err(Error::Stale);
        }
        let ledger = source.ledger;
        let actor = source.actor;
        let (after, actor, deal) = match action {
            Action::Accept(serial) => (ledger.accept(self.now, serial, owner)?, actor, None),
            Action::Deliver(serial) => {
                let (deal, latest) = ledger.preview_delivery(self.now, serial, actor)?;
                (deal.after, latest, Some(deal))
            }
            Action::Trade(offer) => {
                let deal = ledger.preview_trade(self.now, offer, actor.reputation)?;
                (deal.after, actor, Some(deal))
            }
        };
        Ok(Prepared {
            source,
            after,
            actor,
            deal,
        })
    }

    /// Final fallible operation in a synchronous world transaction. Require
    /// the exact source (including tick, claim, serial and both scores). On
    /// success immediately install the checked bag with no intervening work.
    pub fn commit(
        &mut self,
        clock: WorldClock,
        owner: Character,
        prepared: Prepared,
    ) -> Result<(), Error> {
        let id = prepared.source.identity.network_id;
        if self.panel(clock, id, owner)? != prepared.source {
            return Err(Error::Stale);
        }
        let change = self
            .read(id)
            .ok_or(Error::Stale)?
            .stage(id, prepared.after)?;
        self.publish(change);
        if prepared.actor != prepared.source.actor {
            self.publish_standing(prepared.actor);
        }
        Ok(())
    }
}
