use super::*;
use exa_model::{utility::fuel_millijoules, vehicle::FUEL_CAPACITY_MILLIJOULES};

/// Use the actual consumed item from the authoritative inventory candidate.
/// Drive and discard amounts are the exact debits in mJ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer<'a> {
    Load(&'a str),
    Drive(u64),
    Discard(u64),
}

/// Independent cumulative vehicle ledger. New worlds and v28 start at zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Energy {
    loaded: u128,
    driven: u128,
    discarded: u128,
}

impl Energy {
    // Only the archive adapter can reconstruct totals. Validation against
    // every tank follows before the data can leave the module.
    pub(super) fn from_archive(loaded: u128, driven: u128, discarded: u128) -> Self {
        Self {
            loaded,
            driven,
            discarded,
        }
    }

    pub fn loaded_mj(self) -> u128 {
        self.loaded
    }
    pub fn driven_mj(self) -> u128 {
        self.driven
    }
    pub fn discarded_mj(self) -> u128 {
        self.discarded
    }

    fn remaining(self) -> Result<u128> {
        self.loaded
            .checked_sub(self.driven)
            .and_then(|v| v.checked_sub(self.discarded))
            .context("vehicle debits exceed loads")
    }

    /// Prepare on a copy in the same exclusive transaction as the vehicle
    /// change. Replace the ledger only after the expected revision commits.
    /// Skip calls for zero deltas (e.g. coasting).
    pub fn preview(
        mut self,
        transfer: Transfer<'_>,
        before_mj: u64,
        after_mj: u64,
    ) -> Result<Self> {
        ensure!(
            before_mj <= FUEL_CAPACITY_MILLIJOULES
                && after_mj <= FUEL_CAPACITY_MILLIJOULES
                && self.remaining()? >= u128::from(before_mj),
            "invalid vehicle fuel source"
        );
        let (total, amount, delta) = match transfer {
            Transfer::Load(item_id) => (
                &mut self.loaded,
                fuel_millijoules(item_id).context("invalid vehicle fuel item")?,
                after_mj.checked_sub(before_mj),
            ),
            Transfer::Drive(n) => (&mut self.driven, n, before_mj.checked_sub(after_mj)),
            Transfer::Discard(n) => {
                ensure!(after_mj == 0, "discard must empty the vehicle tank");
                (&mut self.discarded, n, Some(before_mj))
            }
        };
        ensure!(amount > 0 && delta == Some(amount), "incorrect fuel delta");
        *total = total
            .checked_add(u128::from(amount))
            .context("vehicle ledger overflow")?;
        Ok(self)
    }

    pub(crate) fn check(self, fleet: &FleetSnapshot) -> Result<()> {
        let stored = fleet
            .vehicles
            .iter()
            .try_fold(0u128, |sum, v| {
                sum.checked_add(u128::from(v.assembly.fuel_millijoules))
            })
            .context("fuel sum overflow")?;
        ensure!(self.remaining()? == stored, "vehicle fuel imbalance");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Transfer::*;

    #[test]
    fn full_width_totals_survive_disk_and_wrapped_debits_are_rejected() {
        use crate::frontier_data::tests::{checkpoint, empty, temp};
        let mut data = empty();
        let c = checkpoint(&data);
        let dir = temp();
        let good = dir.path().join("high.rkyv");
        data.energy = Energy {
            loaded: u128::MAX,
            driven: u128::MAX - 17,
            discarded: 17,
        };
        write_new(&good, c, &data).unwrap();
        assert_eq!(read(&good, c).unwrap(), data);
        data.energy = Energy {
            loaded: 0,
            driven: u128::MAX,
            discarded: 1,
        };
        let bad = dir.path().join("overflow.rkyv");
        assert!(write_new(&bad, c, &data).is_err());
        assert!(!bad.exists());
        archive_io::write_new(&bad, MAGIC, &wire::encode(c, &data).unwrap()).unwrap();
        assert!(read(&bad, c).is_err());
    }

    #[test]
    fn only_whole_fuel_exact_drive_and_full_positive_discard_can_commit() {
        let plank = fuel_millijoules("exa:plank").unwrap();
        let zero = Energy::default();
        for (id, amount) in [
            ("exa:stone", plank),
            ("legacy:exa:plank", plank),
            ("exa:wood", plank),
            ("exa:plank", 12),
            ("exa:plank", plank - 1),
            ("exa:plank", plank * 2),
        ] {
            assert!(zero.preview(Load(id), 0, amount).is_err());
        }
        assert!(zero.preview(Discard(0), 0, 0).is_err());
        assert!(zero.preview(Drive(1), 1, 0).is_err());
        let loaded = zero.preview(Load("exa:plank"), 0, plank).unwrap();
        let source = loaded;
        for (transfer, after) in [
            (Discard(1), plank - 1),
            (Discard(plank), 1),
            (Discard(plank - 1), 0),
            (Drive(0), plank),
            (Drive(2), plank - 1),
            (Load("exa:coal_ore"), plank + FUEL_CAPACITY_MILLIJOULES),
        ] {
            assert!(loaded.preview(transfer, plank, after).is_err());
        }
        let drove = loaded.preview(Drive(1), plank, plank - 1).unwrap();
        let cleared = drove.preview(Discard(plank - 1), plank - 1, 0).unwrap();
        assert_eq!(loaded, source);
        assert_eq!(zero.loaded_mj(), 0);
        assert_eq!(loaded.remaining().unwrap(), u128::from(plank));
        assert_eq!(drove.discarded_mj(), 0);
        assert_eq!(cleared.remaining().unwrap(), 0);
        assert_eq!(cleared.discarded_mj(), u128::from(plank - 1));
    }

    #[test]
    fn checked_preview_preserves_the_source_even_at_u128_limit() {
        let high = Energy {
            loaded: u128::MAX,
            driven: u128::MAX - 1,
            discarded: 0,
        };
        let plank = fuel_millijoules("exa:plank").unwrap();
        assert!(high
            .preview(Load("exa:plank"), 1, 1 + plank)
            .unwrap_err()
            .to_string()
            .contains("overflow"));
        assert!(high.preview(Drive(2), 2, 0).is_err());
        assert!(high.preview(Discard(1), 1, 1).is_err());
        assert!(high.preview(Load("exa:plank"), 0, 0).is_err());
        assert!(high.preview(Drive(1), 0, 1).is_err());
        let after = high.preview(Drive(1), 1, 0).unwrap();
        assert_eq!(after.driven_mj(), u128::MAX);
        assert_eq!(high.driven_mj(), u128::MAX - 1);
        assert!(Energy {
            discarded: 1,
            ..after
        }
        .remaining()
        .is_err());
    }
}
