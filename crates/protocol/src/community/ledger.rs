use super::*;
use std::num::NonZeroU32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Supplies {
    pub planks: u32,
    pub berries: u32,
    pub drinks: u32,
    pub rations: u32,
    pub bandages: u32,
    pub scrap: u32,
}

impl From<StockFields> for Supplies {
    fn from(fields: StockFields) -> Self {
        let StockFields {
            planks,
            berries,
            drinks,
            rations,
            bandages,
            scrap,
        } = fields;
        Self {
            planks,
            berries,
            drinks,
            rations,
            bandages,
            scrap,
        }
    }
}

impl From<Supplies> for StockFields {
    fn from(fields: Supplies) -> Self {
        let Supplies {
            planks,
            berries,
            drinks,
            rations,
            bandages,
            scrap,
        } = fields;
        Self {
            planks,
            berries,
            drinks,
            rations,
            bandages,
            scrap,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Holder {
    Posted,
    Mine { accepted_at: u64 },
    Other { accepted_at: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Phase {
    Waiting {
        ready_at: u64,
    },
    Active {
        opened_at: u64,
        quantity: u32,
        holder: Holder,
    },
}

impl Phase {
    fn for_recipient(phase: relief::Phase, recipient: Character) -> Self {
        match phase {
            relief::Phase::Waiting { ready_at } => Self::Waiting { ready_at },
            relief::Phase::Active(request) => Self::Active {
                opened_at: request.opened_at,
                quantity: request.quantity.get(),
                holder: match request.claim {
                    None => Holder::Posted,
                    Some(relief::Claim { owner, accepted_at }) if owner == recipient => {
                        Holder::Mine { accepted_at }
                    }
                    Some(relief::Claim { accepted_at, .. }) => Holder::Other { accepted_at },
                },
            },
        }
    }

    fn for_preview(self, me: Character) -> Result<relief::Phase, Error> {
        Ok(match self {
            Self::Waiting { ready_at } => relief::Phase::Waiting { ready_at },
            Self::Active {
                opened_at,
                quantity,
                holder,
            } => relief::Phase::Active(relief::Request {
                opened_at,
                quantity: NonZeroU32::new(quantity).ok_or(Error::Ledger)?,
                claim: match holder {
                    Holder::Posted => None,
                    Holder::Mine { accepted_at } => Some(relief::Claim {
                        owner: me,
                        accepted_at,
                    }),
                    Holder::Other { accepted_at } => Some(relief::Claim {
                        owner: Character::new([2; 16], 1).ok_or(Error::Ledger)?,
                        accepted_at,
                    }),
                },
            }),
        })
    }
}

checked_row! {
    /// One immutable display snapshot. Derive deadline, terms and next_supply
    /// from preview_at(tick), never accept a second independent quote.
    #[derive(Copy, Eq)]
    pub struct Panel {
        pub key: PanelKey,
        pub scores: Scores,
        pub faction: u8,
        pub stock: Supplies,
        pub created_at: u64,
        pub tick: u64,
        pub serial: u64,
        pub phase: Phase,
    }
}

impl Panel {
    /// Pass the current server Panel's ledger and authenticated recipient.
    pub fn from_ledger(key: PanelKey, ledger: Relief, actor: Standing) -> Result<Self, Error> {
        let fields = ledger.fields();
        let panel = Self {
            key,
            scores: actor.into(),
            faction: fields.stock.faction() as u8,
            stock: fields.stock.fields().into(),
            created_at: fields.created_at,
            tick: fields.tick,
            serial: fields.serial,
            phase: Phase::for_recipient(fields.phase, actor.owner),
        };
        panel.validate()?;
        Ok(panel)
    }

    pub fn validate(&self) -> Result<(), Error> {
        self.preview_at(self.tick).map(|_| ())
    }

    /// Local display and barter::Request::preview ONLY. Synthetic identities
    /// preserve relative ownership, never use them for authority or persistence.
    /// A newer confirmed online tick is usable only while the facts are unchanged.
    pub fn preview_at(&self, now: u64) -> Result<(Relief, Standing), Error> {
        self.key.validate()?;
        if resident_faction(self.key.id)? as u8 != self.faction {
            return Err(Error::Resident);
        }
        if !(self.tick..=MAX).contains(&now) {
            return Err(Error::Time);
        }
        // Roster creates every resident with a funded first notice.
        if !(1..=MAX).contains(&self.serial) {
            return Err(Error::Serial);
        }
        let reputation = self.scores.reputation()?;
        let owner = Character::new([1; 16], self.scores.generation).ok_or(Error::Generation)?;
        let phase = self.phase.for_preview(owner)?;
        let claimant = match phase {
            relief::Phase::Waiting { ready_at } => {
                if ready_at > MAX {
                    return Err(Error::Time);
                }
                None
            }
            relief::Phase::Active(request) => request.claim.map(|claim| claim.owner),
        };
        let mut fields = relief::Fields {
            stock: Stock::from_fields(self.faction, self.stock.into()).map_err(|_| Error::Stock)?,
            created_at: self.created_at,
            tick: self.tick,
            serial: self.serial,
            phase,
        };
        let ledger = Relief::restore(fields, self.tick, claimant).map_err(|_| Error::Ledger)?;
        if self.key.revision == 1 || (self.serial == 1 && ledger.request().is_some()) {
            let initial = Relief::new(Stock::new(fields.stock.faction()), self.created_at)
                .map_err(|_| Error::Ledger)?;
            let mut original = initial.fields();
            original.tick = self.tick;
            let notice = |state: Relief| state.request().map(|r| (r.opened_at, r.quantity));
            if (self.key.revision == 1 && original != fields) || notice(initial) != notice(ledger) {
                return Err(Error::Ledger);
            }
        }
        ledger
            .check_resident_cooldown()
            .map_err(|_| Error::Ledger)?;
        if ledger.deadline().is_some_and(|end| now >= end || end > MAX)
            || ledger.next_supply() > MAX
        {
            return Err(Error::Time);
        }
        let current = if now == self.tick {
            ledger
        } else {
            // Do not silently accept a restock or newly issued notice on an old token.
            let advanced = ledger.advance(now, None).map_err(|_| Error::Time)?.after;
            fields.tick = now;
            if advanced.fields() != fields || advanced.next_supply() > MAX {
                return Err(Error::Time);
            }
            advanced
        };
        Ok((current, Standing { owner, reputation }))
    }
}

checked_row! {
    /// One remote navigation hint for the recipient's own outstanding delivery.
    /// No stock, panel token or access rights travel with it.
    #[derive(Copy)]
    pub struct Tracking {
        pub generation: u32,
        pub id: u32,
        pub faction: u8,
        pub position: [f32; 3],
        pub tick: u64,
        pub serial: u64,
        pub quantity: u32,
        pub deadline: u64,
    }
}

impl Tracking {
    /// Only emit after advancing the authoritative ledger. Claim ownership
    /// requires the entire Character, even if this UUID has since reconnected.
    pub fn from_ledger(
        id: u32,
        position: [f32; 3],
        ledger: Relief,
        recipient: Character,
    ) -> Result<Self, Error> {
        let request = ledger.request().ok_or(Error::Ledger)?;
        if request.claim.map(|c| c.owner) != Some(recipient) {
            return Err(Error::Ledger);
        }
        let fields = ledger.fields();
        let row = Self {
            generation: recipient.generation(),
            id,
            faction: fields.stock.faction() as u8,
            position,
            tick: fields.tick,
            serial: fields.serial,
            quantity: request.quantity.get(),
            deadline: ledger.deadline().ok_or(Error::Ledger)?,
        };
        row.validate()?;
        Ok(row)
    }

    pub fn validate(&self) -> Result<(), Error> {
        check_location(self.id, self.faction, self.position)?;
        if self.generation == 0 {
            return Err(Error::Generation);
        }
        let accepted_at = self
            .deadline
            .checked_sub(relief::DELIVERY_TICKS)
            .ok_or(Error::Time)?;
        if self.deadline > MAX || !(accepted_at..self.deadline).contains(&self.tick) {
            return Err(Error::Time);
        }
        if !(1..=1 + accepted_at / relief::COOLDOWN_TICKS).contains(&self.serial) {
            return Err(Error::Serial);
        }
        // Current wire limit for an A3 relief shipment, not a price calculation.
        if !(1..=2).contains(&self.quantity) {
            return Err(Error::Ledger);
        }
        Ok(())
    }
}
