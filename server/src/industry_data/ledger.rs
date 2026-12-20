use exa_model::{utility::PURIFIER_MILLIJOULES_PER_SERVING, Equipment, UtilityInventory};
use rkyv::{Archive, Deserialize, Serialize};

/// External transfers are explicit; energy includes the fluid's gravitational energy.
#[derive(Archive, Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct ExchangeLedger {
    pub injected_moles: f64,
    pub drained_moles: f64,
    pub injected_energy_j: f64,
    pub drained_energy_j: f64,
    pub pump_work_j: f64,
    pub hydro_injected_moles: [f64; 2],
    pub hydro_drained_moles: [f64; 2],
    pub hydro_injected_energy_j: f64,
    pub hydro_drained_energy_j: f64,
    pub heat_added_j: f64,
    pub heat_removed_j: f64,
    pub utility: UtilityLedger,
}
impl ExchangeLedger {
    /// Checks counters in isolation. Use valid_for before committing inventory changes.
    pub fn valid(&self) -> bool {
        [
            self.injected_moles,
            self.drained_moles,
            self.injected_energy_j,
            self.drained_energy_j,
            self.pump_work_j,
            self.heat_added_j,
            self.heat_removed_j,
        ]
        .iter()
        .chain(&self.hydro_injected_moles)
        .chain(&self.hydro_drained_moles)
        .all(|v| v.is_finite() && *v >= 0.0 && *v <= 1e24)
            && [self.hydro_injected_energy_j, self.hydro_drained_energy_j]
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 1e24)
            && self.utility.remaining().is_some()
    }

    /// Supply every post-transaction device once, including inactive and disconnected ones.
    /// Equipment validity and uniqueness are checked separately by the caller.
    pub fn valid_for<'a>(&self, devices: impl IntoIterator<Item = &'a Equipment>) -> bool {
        if !self.valid() {
            return false;
        }
        let inventory = devices
            .into_iter()
            .try_fold((0u64, 0u64), |(fuel, water), device| {
                Some(match device.utility {
                    Some(UtilityInventory::Fuel(mj)) => (fuel.checked_add(mj)?, water),
                    Some(UtilityInventory::DrinkingWater(n)) => {
                        (fuel, water.checked_add(u64::from(n))?)
                    }
                    None => (fuel, water),
                })
            });
        inventory == self.utility.remaining()
    }
}

/// Net work in mJ and whole servings. Mechanical pump work is a separate
/// historical total, including sandbox operation without fuel consumption.
#[derive(Archive, Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UtilityLedger {
    pub fuel_loaded_mj: u64,
    pub fuel_discarded_mj: u64,
    pub pump_mj: u64,
    pub intake_mj: u64,
    pub purifier_mj: u64,
    pub produced: u64,
    pub collected: u64,
}

impl UtilityLedger {
    /// Stage one complete transaction. A failed addition leaves the old ledger intact.
    pub fn checked_add(self, delta: Self) -> Option<Self> {
        self.remaining()?;
        let next = Self {
            fuel_loaded_mj: self.fuel_loaded_mj.checked_add(delta.fuel_loaded_mj)?,
            fuel_discarded_mj: self
                .fuel_discarded_mj
                .checked_add(delta.fuel_discarded_mj)?,
            pump_mj: self.pump_mj.checked_add(delta.pump_mj)?,
            intake_mj: self.intake_mj.checked_add(delta.intake_mj)?,
            purifier_mj: self.purifier_mj.checked_add(delta.purifier_mj)?,
            produced: self.produced.checked_add(delta.produced)?,
            collected: self.collected.checked_add(delta.collected)?,
        };
        next.remaining()?;
        Some(next)
    }

    fn remaining(&self) -> Option<(u64, u64)> {
        if self
            .produced
            .checked_mul(PURIFIER_MILLIJOULES_PER_SERVING)?
            != self.purifier_mj
        {
            return None;
        }
        let fuel = self
            .fuel_loaded_mj
            .checked_sub(self.fuel_discarded_mj)?
            .checked_sub(self.pump_mj)?
            .checked_sub(self.intake_mj)?
            .checked_sub(self.purifier_mj)?;
        Some((fuel, self.produced.checked_sub(self.collected)?))
    }
}
