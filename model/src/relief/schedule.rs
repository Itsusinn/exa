use super::*;
use crate::community::Good;

const DEPOT_LIMIT: u32 = 12;

impl Relief {
    /// The world must separately verify NPC identity and faction. Pass the
    /// current living character matching the saved claimant, even if offline.
    /// Older ledgers are valid only as of their own tick. Advance before use.
    pub fn restore(
        fields: Fields,
        world_tick: u64,
        living_owner: Option<Character>,
    ) -> Result<Self, Error> {
        let Fields {
            stock,
            created_at,
            tick,
            serial,
            phase,
        } = fields;
        if world_tick > MAX_TICK || tick > world_tick || created_at > tick {
            return Err(Error::InvalidTime);
        }
        let ledger = Self(fields);
        if ledger.request().and_then(|r| r.claim).map(|c| c.owner) != living_owner {
            return Err(Error::WrongOwner);
        }
        match phase {
            Phase::Waiting { ready_at } => {
                if ready_at < created_at
                    || ready_at > tick + COOLDOWN_TICKS
                    || (serial == 0 && ready_at != created_at)
                    || serial > (ready_at - created_at) / COOLDOWN_TICKS
                    || (ready_at <= tick && ledger.quote()?.is_some())
                {
                    return Err(Error::InvalidState);
                }
                // After a close there can be at most a full relief target,
                // with no other inbound relief until another delivery.
                if serial != 0 {
                    let closed_at = ready_at - COOLDOWN_TICKS;
                    let consumed = ledger.periods(closed_at, tick).min(u64::from(TARGET));
                    if stock.count(stock.faction().relief()) > TARGET - consumed as u32 {
                        return Err(Error::InvalidState);
                    }
                }
            }
            Phase::Active(request) => {
                let Request {
                    opened_at,
                    quantity,
                    claim,
                } = request;
                if opened_at < created_at
                    || opened_at > tick
                    || serial == 0
                    || serial - 1 > (opened_at - created_at) / COOLDOWN_TICKS
                    || quantity.get() > TARGET
                    || claim.is_some_and(|c| {
                        c.accepted_at < opened_at
                            || c.accepted_at > tick
                            || c.accepted_at >= opened_at + OFFER_TICKS
                    })
                    || ledger.deadline().is_none_or(|end| end <= tick)
                {
                    return Err(Error::InvalidState);
                }
                // Only periodic consumption can change relief stock in flight.
                // Even if the gap grew, never reprice the posted exchange.
                let initial = TARGET - quantity.get();
                let used = ledger.periods(opened_at, tick).min(u64::from(initial)) as u32;
                if stock.count(stock.faction().relief()) != initial - used {
                    return Err(Error::InvalidState);
                }
                stock.preview_aid(quantity, quantity)?;
            }
        }
        Ok(ledger)
    }

    fn periods(self, from: u64, to: u64) -> u64 {
        (to - self.0.created_at) / SUPPLY_TICKS - (from - self.0.created_at) / SUPPLY_TICKS
    }

    pub fn next_supply(self) -> u64 {
        self.0.tick + SUPPLY_TICKS - (self.0.tick - self.0.created_at) % SUPPLY_TICKS
    }

    /// Every caravan takes up to 4 planks and 3 berries out of the settlement.
    /// The faction brings one specialty from outside, plus two more if the
    /// residents could feed/water the crew this period. No retroactive credit
    /// for supplies delivered after an arrival. Excess stock is never trimmed.
    fn supply_until(&mut self, now: u64, report: &mut Supply) -> Result<(), Error> {
        let periods = self.periods(self.0.tick, now);
        self.0.tick = now;
        if periods == 0 {
            return Ok(());
        }
        report.arrivals += periods;
        let stock = &mut self.0.stock;
        let faction = stock.faction();
        let before = report.relief_used;
        for (good, rate, exported) in [
            (faction.relief(), 1, &mut report.relief_used),
            (Good::Plank, 4, &mut report.planks_exported),
            (Good::Berries, 3, &mut report.berries_exported),
        ] {
            let amount = (periods * rate).min(u64::from(stock.count(good))) as u32;
            if let Some(quantity) = NonZeroU32::new(amount) {
                *stock = stock.consumed(Bundle { good, quantity })?;
                *exported += amount;
            }
        }
        let good = faction.specialty();
        let space = DEPOT_LIMIT.saturating_sub(stock.count(good));
        // Count only rations/drinks used in this interval.
        let fed = report.relief_used - before;
        let added = (periods + 2 * u64::from(fed)).min(u64::from(space)) as u32;
        if let Some(quantity) = NonZeroU32::new(added) {
            *stock = stock.supplied(Bundle { good, quantity })?;
            report.specialty_added += added;
        }
        Ok(())
    }

    fn quote(self) -> Result<Option<NonZeroU32>, Error> {
        let stock = self.0.stock;
        let faction = stock.faction();
        let target = Bundle {
            good: faction.relief(),
            quantity: NonZeroU32::new(TARGET).unwrap(),
        };
        Ok(stock
            .shortfall(target)?
            .filter(|gap| gap.quantity.get() <= stock.count(faction.specialty()))
            .map(|gap| gap.quantity))
    }

    /// Settle from the authoritative clock, never elapsed wall time. Supply
    /// arrives before expiry on ties, then the new notice precedes actions.
    /// A due claim requires the exact owner's current scores (also offline).
    pub fn advance(mut self, now: u64, owner: Option<Standing>) -> Result<Update, Error> {
        if now < self.0.tick || now > MAX_TICK {
            return Err(Error::InvalidTime);
        }
        let mut update = Update {
            after: self,
            supply: Supply::default(),
            unclaimed_expirations: 0,
            default: None,
        };
        if let Some(deadline) = self.deadline().filter(|&end| end <= now) {
            self.supply_until(deadline, &mut update.supply)?;
            if let Some(claim) = self.request().and_then(|r| r.claim) {
                let actor = owner
                    .filter(|s| s.owner == claim.owner)
                    .ok_or(Error::WrongOwner)?;
                update.default = Some(self.default_claim(actor)?);
            } else {
                update.unclaimed_expirations = 1;
                self.close();
            }
        }
        if let Phase::Waiting { ready_at } = self.0.phase {
            if ready_at <= now {
                self.supply_until(ready_at.max(self.0.tick), &mut update.supply)?;
                self.issue_until(now, &mut update)?;
            }
        }
        self.supply_until(now, &mut update.supply)?;
        update.after = self;
        Ok(update)
    }

    /// Skip directly to the first fundable shortage, then the last notice.
    /// Without player actions, shortage persists and every later cycle sees
    /// at least one caravan, so even a one-unit quote can grow to two.
    fn issue_until(&mut self, now: u64, update: &mut Update) -> Result<(), Error> {
        if self.quote()?.is_none() {
            let stock = self.0.stock;
            let food = stock.count(stock.faction().relief());
            let wait = if food == 0 {
                TARGET - stock.count(stock.faction().specialty())
            } else {
                // Each occupied period funds a full reward, even from zero.
                food.saturating_sub(TARGET - 1).max(1)
            };
            if self.periods(self.0.tick, now) < u64::from(wait) {
                return Ok(());
            }
            let first = self.next_supply() + u64::from(wait - 1) * SUPPLY_TICKS;
            self.supply_until(first, &mut update.supply)?;
        }
        let skipped = (now - self.0.tick) / SUPPLY_TICKS;
        let opened_at = self.0.tick + skipped * SUPPLY_TICKS;
        self.supply_until(opened_at, &mut update.supply)?;
        self.0.serial = self
            .0
            .serial
            .checked_add(skipped + 1)
            .ok_or(Error::InvalidState)?;
        update.unclaimed_expirations += skipped;
        self.0.phase = if now >= opened_at + OFFER_TICKS {
            update.unclaimed_expirations += 1;
            Phase::Waiting {
                ready_at: opened_at + SUPPLY_TICKS,
            }
        } else {
            Phase::Active(Request {
                opened_at,
                quantity: self.quote()?.ok_or(Error::InvalidState)?,
                claim: None,
            })
        };
        Ok(())
    }
}
