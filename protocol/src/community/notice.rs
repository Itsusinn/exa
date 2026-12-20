//! Public projection of a settled A3 ledger. No recipient or access rights.

use super::{resident_faction, Error, Holder, Panel, Phase, Resident, Tracking, MAX};
use exa_model::relief::{self, Relief, COOLDOWN_TICKS, DELIVERY_TICKS, OFFER_TICKS, SUPPLY_TICKS};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[cfg(test)]
mod tests;

/// Deadlines are exclusive world ticks. Goods follow the resident's faction.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum NoticeState {
    /// Earliest possible reissue. Funding or demand may still be absent.
    Waiting {
        ready_at: u64,
    },
    Posted {
        quantity: u32,
        deadline: u64,
    },
    Claimed {
        quantity: u32,
        deadline: u64,
    },
}

/// One per visible resident. The serial identifies the last issue even
/// while waiting. Creation anchors both the first issue and caravan cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Notice {
    pub id: u32,
    pub created_at: u64,
    pub tick: u64,
    pub serial: u64,
    pub next_supply: u64,
    pub state: NoticeState,
}

impl Notice {
    /// Read the current ledger only. The caller settles time before projection.
    pub fn from_ledger(id: u32, ledger: Relief) -> Result<Self, Error> {
        let fields = ledger.fields();
        if resident_faction(id)? != fields.stock.faction() {
            return Err(Error::Resident);
        }
        let state = match fields.phase {
            relief::Phase::Waiting { ready_at } => NoticeState::Waiting { ready_at },
            relief::Phase::Active(request) => {
                // A claim's deadline no longer reveals its original opening.
                if fields.serial == 1 && request.opened_at != fields.created_at {
                    return Err(Error::Time);
                }
                let deadline = ledger.deadline().ok_or(Error::Ledger)?;
                let quantity = request.quantity.get();
                if request.claim.is_some() {
                    NoticeState::Claimed { quantity, deadline }
                } else {
                    NoticeState::Posted { quantity, deadline }
                }
            }
        };
        let row = Self {
            id,
            created_at: fields.created_at,
            tick: fields.tick,
            serial: fields.serial,
            next_supply: ledger.next_supply(),
            state,
        };
        row.validate()?;
        Ok(row)
    }

    /// Check only public facts. Stock, actual issue history and ownership
    /// cannot be reconstructed from a notice.
    pub fn validate(&self) -> Result<(), Error> {
        resident_faction(self.id)?;
        if !(1..=MAX).contains(&self.serial) {
            return Err(Error::Serial);
        }
        if self.created_at > self.tick
            || self.next_supply > MAX
            || self.next_supply <= self.tick
            || self.next_supply - self.tick > SUPPLY_TICKS
            || !(self.next_supply - self.created_at).is_multiple_of(SUPPLY_TICKS)
        {
            return Err(Error::Time);
        }
        // Every previous issue closed and cooled down before this one.
        // A claim may start later than its (hidden) opening, never earlier.
        let start = match self.state {
            NoticeState::Waiting { ready_at } => {
                let closed = ready_at.checked_sub(COOLDOWN_TICKS).ok_or(Error::Time)?;
                if ready_at > MAX || closed > self.tick {
                    return Err(Error::Time);
                }
                if self.serial == 1
                    && closed.saturating_sub(self.created_at) >= OFFER_TICKS + DELIVERY_TICKS
                {
                    return Err(Error::Time);
                }
                closed
            }
            NoticeState::Posted { quantity, deadline } => {
                let opened = self.active_start(quantity, deadline, OFFER_TICKS)?;
                if self.serial == 1 && opened != self.created_at {
                    return Err(Error::Time);
                }
                opened
            }
            NoticeState::Claimed { quantity, deadline } => {
                let accepted = self.active_start(quantity, deadline, DELIVERY_TICKS)?;
                if self.serial == 1 && accepted.saturating_sub(self.created_at) >= OFFER_TICKS {
                    return Err(Error::Time);
                }
                accepted
            }
        };
        let elapsed = start.checked_sub(self.created_at).ok_or(Error::Time)?;
        if self.serial - 1 > elapsed / COOLDOWN_TICKS {
            return Err(Error::Serial);
        }
        Ok(())
    }

    fn active_start(&self, quantity: u32, end: u64, duration: u64) -> Result<u64, Error> {
        // Same A3 shipment limit as Tracking. Roster always funds a full first issue.
        if !(1..=2).contains(&quantity) || (self.serial == 1 && quantity != 2) {
            return Err(Error::Ledger);
        }
        let start = end.checked_sub(duration).ok_or(Error::Time)?;
        if end > MAX || !(start..end).contains(&self.tick) {
            return Err(Error::Time);
        }
        Ok(start)
    }

    /// Pair with the same frame's resident and independent clock. Pass only
    /// matching private rows, if present. The private envelope must separately
    /// bind the recipient's life. A claim alone never implies local ownership.
    pub fn validate_for(
        &self,
        resident: &Resident,
        elapsed_ticks: u64,
        panel: Option<&Panel>,
        tracking: Option<&Tracking>,
    ) -> Result<(), Error> {
        self.validate()?;
        resident.validate()?;
        if self.id != resident.id {
            return Err(Error::Resident);
        }
        if self.tick != elapsed_ticks {
            return Err(Error::Time);
        }
        if let Some(panel) = panel {
            let (ledger, _) = panel.preview_at(elapsed_ticks)?;
            if Self::from_ledger(panel.key.id, ledger)? != *self {
                return Err(Error::Ledger);
            }
        }
        if let Some(row) = tracking {
            row.validate()?;
            if row.id != self.id
                || row.faction != resident.faction
                || row.position != resident.position
            {
                return Err(Error::Resident);
            }
            if row.tick != elapsed_ticks {
                return Err(Error::Time);
            }
            let claimed = NoticeState::Claimed {
                quantity: row.quantity,
                deadline: row.deadline,
            };
            if row.serial != self.serial || self.state != claimed {
                return Err(Error::Ledger);
            }
            if let Some(panel) = panel {
                if row.generation != panel.scores.generation {
                    return Err(Error::Generation);
                }
                if !matches!(
                    panel.phase,
                    Phase::Active {
                        holder: Holder::Mine { .. },
                        ..
                    }
                ) {
                    return Err(Error::Ledger);
                }
            }
        }
        Ok(())
    }
}

// Keep validation symmetric without changing any existing row's wire format.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Notice", deny_unknown_fields)]
struct Wire {
    id: u32,
    created_at: u64,
    tick: u64,
    serial: u64,
    next_supply: u64,
    state: NoticeState,
}

impl Serialize for Notice {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.validate().map_err(|e| {
            <S::Error as serde::ser::Error>::custom(format_args!("invalid notice: {e:?}"))
        })?;
        Wire::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Notice {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let row = Wire::deserialize(deserializer)?;
        row.validate().map_err(|e| {
            <D::Error as serde::de::Error>::custom(format_args!("invalid notice: {e:?}"))
        })?;
        Ok(row)
    }
}
