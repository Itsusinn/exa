//! Survivor barter and relief supplies. One stock per NPC, one reputation
//! per character generation. The caller owns both identities and commits a
//! preview only together with the corresponding player inventory changes.

use crate::item;
use std::num::NonZeroU32;

/// Stable saved IDs. Role is derived, never a second independent fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Faction {
    ValleyAid = 1,
    RoadCrew = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Medic,
    Mechanic,
}

impl Faction {
    pub const ALL: [Self; 2] = [Self::ValleyAid, Self::RoadCrew];

    pub fn from_id(id: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|faction| *faction as u8 == id)
    }

    pub const fn role(self) -> Role {
        match self {
            Self::ValleyAid => Role::Medic,
            Self::RoadCrew => Role::Mechanic,
        }
    }

    pub const fn relief(self) -> Good {
        match self {
            Self::ValleyAid => Good::Drink,
            Self::RoadCrew => Good::Ration,
        }
    }

    pub const fn specialty(self) -> Good {
        match self {
            Self::ValleyAid => Good::Bandage,
            Self::RoadCrew => Good::Scrap,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attitude {
    Wary,
    Neutral,
    Trusted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AidOutcome {
    Delivered,
    Defaulted,
}

/// Scores in the closed interval -2..=2. Fresh generations start at zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reputation {
    valley_aid: i8,
    road_crew: i8,
}

impl Reputation {
    pub const LIMIT: i8 = 2;

    pub fn from_scores(valley_aid: i8, road_crew: i8) -> Option<Self> {
        let valid = -Self::LIMIT..=Self::LIMIT;
        (valid.contains(&valley_aid) && valid.contains(&road_crew)).then_some(Self {
            valley_aid,
            road_crew,
        })
    }

    pub const fn score(self, faction: Faction) -> i8 {
        match faction {
            Faction::ValleyAid => self.valley_aid,
            Faction::RoadCrew => self.road_crew,
        }
    }

    pub const fn attitude(self, faction: Faction) -> Attitude {
        match self.score(faction) {
            ..=-1 => Attitude::Wary,
            0 => Attitude::Neutral,
            1.. => Attitude::Trusted,
        }
    }

    /// Only for a newly settled request. Deduplication belongs to the caller.
    #[must_use]
    pub fn after_aid(mut self, faction: Faction, outcome: AidOutcome) -> Self {
        let score = match faction {
            Faction::ValleyAid => &mut self.valley_aid,
            Faction::RoadCrew => &mut self.road_crew,
        };
        *score = match outcome {
            AidOutcome::Delivered => (*score + 1).min(Self::LIMIT),
            AidOutcome::Defaulted => (*score - 1).max(-Self::LIMIT),
        };
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Good {
    Plank,
    Berries,
    Drink,
    Ration,
    Bandage,
    Scrap,
}

impl Good {
    pub const ALL: [Self; 6] = [
        Self::Plank,
        Self::Berries,
        Self::Drink,
        Self::Ration,
        Self::Bandage,
        Self::Scrap,
    ];

    pub const fn item_id(self) -> &'static str {
        match self {
            Self::Plank => "exa:plank",
            Self::Berries => item::BERRIES,
            Self::Drink => item::DRINK,
            Self::Ration => item::RATION,
            Self::Bandage => item::BANDAGE,
            Self::Scrap => "exa:craft/scrap",
        }
    }
}

/// Each NPC can hold one stack per accepted good. Unused goods must be zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StockFields {
    pub planks: u32,
    pub berries: u32,
    pub drinks: u32,
    pub rations: u32,
    pub bandages: u32,
    pub scrap: u32,
}

impl StockFields {
    fn slot(&mut self, good: Good) -> &mut u32 {
        match good {
            Good::Plank => &mut self.planks,
            Good::Berries => &mut self.berries,
            Good::Drink => &mut self.drinks,
            Good::Ration => &mut self.rations,
            Good::Bandage => &mut self.bandages,
            Good::Scrap => &mut self.scrap,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stock {
    faction: Faction,
    fields: StockFields,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TradeError {
    UnknownFaction,
    Unsupported(Good),
    Insufficient(Good),
    Full(Good),
    TrustRequired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub good: Good,
    pub quantity: NonZeroU32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    Basic,
    Trusted,
}

impl Offer {
    pub const ALL: [Self; 2] = [Self::Basic, Self::Trusted];

    /// Show even locked or sold-out offers. Only the server's fresh
    /// Stock::preview_trade decides whether the NPC can honor an offer.
    pub const fn terms(self, faction: Faction) -> Terms {
        let (good, cost) = match (self, faction) {
            (Self::Basic, Faction::ValleyAid) => (Good::Plank, 3),
            (Self::Basic, Faction::RoadCrew) => (Good::Plank, 4),
            (Self::Trusted, Faction::ValleyAid) => (Good::Berries, 2),
            (Self::Trusted, Faction::RoadCrew) => (Good::Berries, 3),
        };
        Terms {
            player_pays: Bundle {
                good,
                quantity: NonZeroU32::new(cost).unwrap(),
            },
            player_receives: Bundle {
                good: faction.specialty(),
                quantity: NonZeroU32::MIN,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terms {
    pub player_pays: Bundle,
    pub player_receives: Bundle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exchange {
    pub terms: Terms,
    pub stock_after: Stock,
}

impl Stock {
    pub fn from_fields(faction_id: u8, fields: StockFields) -> Result<Self, TradeError> {
        let faction = Faction::from_id(faction_id).ok_or(TradeError::UnknownFaction)?;
        let stock = Self { faction, fields };
        for good in Good::ALL {
            if stock.count(good) != 0 {
                stock.check_good(good)?;
                if stock.count(good) > item::ITEM_STACK_LIMIT {
                    return Err(TradeError::Full(good));
                }
            }
        }
        Ok(stock)
    }

    pub fn new(faction: Faction) -> Self {
        let mut fields = StockFields::default();
        *fields.slot(faction.specialty()) = 8;
        Self { faction, fields }
    }

    pub const fn faction(self) -> Faction {
        self.faction
    }

    pub const fn fields(self) -> StockFields {
        self.fields
    }

    pub fn count(self, good: Good) -> u32 {
        *self.fields().slot(good)
    }

    fn check_good(self, good: Good) -> Result<(), TradeError> {
        if matches!(good, Good::Plank | Good::Berries)
            || good == self.faction.relief()
            || good == self.faction.specialty()
        {
            Ok(())
        } else {
            Err(TradeError::Unsupported(good))
        }
    }

    /// Missing quantity up to the caller's target, or None if already met.
    /// A target above capacity can never be met, even in an empty stock.
    pub fn shortfall(self, target: Bundle) -> Result<Option<Bundle>, TradeError> {
        self.check_good(target.good)?;
        if target.quantity.get() > item::ITEM_STACK_LIMIT {
            return Err(TradeError::Full(target.good));
        }
        let missing = target
            .quantity
            .get()
            .saturating_sub(self.count(target.good));
        Ok(NonZeroU32::new(missing).map(|quantity| Bundle {
            good: target.good,
            quantity,
        }))
    }

    /// Exact external supply or delivery. The caller must account for its source.
    pub fn supplied(mut self, bundle: Bundle) -> Result<Self, TradeError> {
        self.check_good(bundle.good)?;
        let slot = self.fields.slot(bundle.good);
        if bundle.quantity.get() > item::ITEM_STACK_LIMIT - *slot {
            return Err(TradeError::Full(bundle.good));
        }
        *slot += bundle.quantity.get();
        Ok(self)
    }

    /// Exact consumption, including losses during a shortage.
    pub fn consumed(mut self, bundle: Bundle) -> Result<Self, TradeError> {
        self.check_good(bundle.good)?;
        let slot = self.fields.slot(bundle.good);
        *slot = slot
            .checked_sub(bundle.quantity.get())
            .ok_or(TradeError::Insufficient(bundle.good))?;
        Ok(self)
    }

    pub fn preview_trade(
        self,
        offer: Offer,
        reputation: Reputation,
    ) -> Result<Exchange, TradeError> {
        if offer == Offer::Trusted && reputation.attitude(self.faction) != Attitude::Trusted {
            return Err(TradeError::TrustRequired);
        }
        self.preview(offer.terms(self.faction))
    }

    /// Aid remains open even to wary characters. Quantities must come from
    /// the authoritative request. Deadlines and eligibility are external.
    pub fn preview_aid(
        self,
        delivery: NonZeroU32,
        reward: NonZeroU32,
    ) -> Result<Exchange, TradeError> {
        self.preview(Terms {
            player_pays: Bundle {
                good: self.faction.relief(),
                quantity: delivery,
            },
            player_receives: Bundle {
                good: self.faction.specialty(),
                quantity: reward,
            },
        })
    }

    fn preview(self, terms: Terms) -> Result<Exchange, TradeError> {
        let stock_after = self
            .consumed(terms.player_receives)?
            .supplied(terms.player_pays)?;
        Ok(Exchange { terms, stock_after })
    }
}

#[cfg(test)]
mod tests;
