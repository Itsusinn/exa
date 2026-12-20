//! Per-device fuel and finished water. Fuel values are usable net work for
//! game balance, not physical heating values. One industrial step lasts 0.2 s.
//! The caller owns device identity, enablement and atomic inventory/ledger commits.

pub const GENERATOR_CAPACITY_MILLIJOULES: u64 = 3_840_000_000;
/// 4 kW over one industrial step.
pub const GENERATOR_STEP_MILLIJOULES: u64 = 800_000;

pub const PURIFIER_PRODUCT: &str = crate::item::DRINK;
pub const PURIFIER_CAPACITY: u32 = 64;
pub const PURIFIER_LITERS_PER_SERVING: f64 = 0.5;
pub const PURIFIER_MILLIJOULES_PER_SERVING: u64 = 300_000;

pub const INTAKE_LITERS_PER_STEP: f64 = 10.0;
pub const INTAKE_TEMPERATURE_K: f64 = 293.15;
/// Charge only for the volume actually accepted by the tank.
pub const INTAKE_J_PER_LITER: f64 = 20.0;

/// Available work in mJ for exactly one item with this stable ID.
pub fn fuel_millijoules(item_id: &str) -> Option<u64> {
    match item_id {
        "exa:wood" | "exa:birch_wood" | "exa:pine_wood" => Some(240_000_000),
        "exa:plank" => Some(60_000_000),
        "exa:coal_ore" => Some(960_000_000),
        _ => None,
    }
}

/// Round positive work up to a whole mJ. Reject out-of-range work before
/// casting, since the saturating float cast would hide an overflow.
pub fn joules_to_millijoules_ceil(joules: f64) -> Option<u64> {
    if !joules.is_finite() || joules < 0.0 {
        return None;
    }
    let scaled = joules * 1000.0;
    if scaled < (1_u64 << 53) as f64 {
        return Some(scaled.ceil() as u64);
    }
    // Above the exact integer range of f64, scale the whole joules in
    // integer arithmetic. u64::MAX as f64 rounds to 2^64 (exclusive).
    if scaled >= u64::MAX as f64 {
        return None;
    }
    (joules as u64)
        .checked_mul(1000)?
        .checked_add((joules.fract() * 1000.0).ceil() as u64)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GeneratorFuel(u64);

impl GeneratorFuel {
    pub fn from_millijoules(remaining: u64) -> Option<Self> {
        (remaining <= GENERATOR_CAPACITY_MILLIJOULES).then_some(Self(remaining))
    }

    pub fn remaining_millijoules(self) -> u64 {
        self.0
    }

    /// Maximum output if enabled, before allocating this step's loads.
    pub fn available_step_millijoules(self) -> u64 {
        self.0.min(GENERATOR_STEP_MILLIJOULES)
    }

    /// Return the credited mJ for accounting. An item must fit in full.
    pub fn load_one(&mut self, item_id: &str) -> Option<u64> {
        let credit = fuel_millijoules(item_id)?;
        *self = Self::from_millijoules(self.0.checked_add(credit)?)?;
        Some(credit)
    }

    /// Call once with total actual output across all loads for this step.
    /// No load (including when stopped) costs zero and preserves the fuel.
    #[must_use]
    pub fn consume_step(&mut self, millijoules: u64) -> bool {
        if millijoules > self.available_step_millijoules() {
            return false;
        }
        self.0 -= millijoules;
        true
    }

    /// Explicitly discard all remaining fuel. Record the returned mJ as
    /// discarded work, with no item refund.
    #[must_use]
    pub fn discard(&mut self) -> u64 {
        std::mem::take(&mut self.0)
    }
}

/// Finished servings of [`PURIFIER_PRODUCT`] awaiting collection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PurifierStock(u32);

impl PurifierStock {
    pub fn from_servings(servings: u32) -> Option<Self> {
        (servings <= PURIFIER_CAPACITY).then_some(Self(servings))
    }

    pub fn servings(self) -> u32 {
        self.0
    }

    /// Call at most once per industrial step, together with the water and
    /// power deductions. A full stock rejects production.
    #[must_use]
    pub fn produce_one(&mut self) -> bool {
        if self.0 == PURIFIER_CAPACITY {
            return false;
        }
        self.0 += 1;
        true
    }

    /// Remove the entire requested positive quantity or leave stock unchanged.
    #[must_use]
    pub fn take(&mut self, servings: u32) -> bool {
        if servings == 0 || servings > self.0 {
            return false;
        }
        self.0 -= servings;
        true
    }
}

#[cfg(test)]
mod tests;
