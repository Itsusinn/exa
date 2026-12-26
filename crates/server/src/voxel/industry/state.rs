//! Authority-owned counters, ledger and publication of validated equipment changes.
use crate::industry_data::ExchangeLedger;
use crate::voxel::{industrial_commit, inventory, pipe_laying};
use anyhow::{Context, Result};
use exa_model::{Equipment, PlayerInventory, MAX_EQUIPMENT};
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

// Unlike render geometry, a fixed installation includes the full construction
// specification. Controls and flow candidates have different rules for other fields.
pub(super) fn same_installation(old: &Equipment, device: &Equipment) -> bool {
    old.id == device.id
        && old.kind == device.kind
        && old.origin == device.origin
        && old.axis == device.axis
        && old.pipe_ends == device.pipe_ends
        && old.tank_size == device.tank_size
        && old.column_design == device.column_design
}

#[derive(Debug)]
pub(in crate::voxel) struct IndustryState {
    revision: u64,
    interrupted: bool,
    next_equipment_id: u64,
    ledger: ExchangeLedger,
    assembly_structure: Vec<crate::assembly::Structure>,
}

impl IndustryState {
    pub(in crate::voxel) fn revision(&self) -> u64 {
        self.revision
    }
    pub(in crate::voxel) fn next_equipment_id(&self) -> u64 {
        self.next_equipment_id
    }
    pub(in crate::voxel) fn ledger(&self) -> ExchangeLedger {
        self.ledger.clone()
    }
    pub(in crate::voxel) fn ledger_ref(&self) -> &ExchangeLedger {
        &self.ledger
    }
    pub(in crate::voxel) fn assembly_structure(&self) -> &[crate::assembly::Structure] {
        &self.assembly_structure
    }
    pub(in crate::voxel) fn interrupt(&mut self) {
        self.interrupted = true;
    }
    pub(in crate::voxel) fn take_interrupted(&mut self) -> bool {
        std::mem::take(&mut self.interrupted)
    }

    fn validate_revision(&self, revision: u64) -> anyhow::Result<()> {
        anyhow::ensure!(
            revision == inventory::next_revision(self.revision)?,
            "stale industrial revision"
        );
        Ok(())
    }

    // Placement checks this before space conflicts. Publication derives it again
    // from the current sequence, never from a caller-supplied counter.
    pub(super) fn placement_successor(&self) -> Result<u64> {
        self.next_equipment_id
            .checked_add(1)
            .filter(|id| *id <= i64::MAX as u64)
            .context("设备标识已耗尽。")
    }

    pub(super) fn commit_placement(
        &mut self,
        records: &mut BTreeMap<u64, Equipment>,
        device: Equipment,
    ) -> Result<()> {
        self.validate_revision(device.revision)?;
        let next_id = self.placement_successor()?;
        anyhow::ensure!(
            device.valid()
                && device.id == self.next_equipment_id
                && device.is_empty()
                && device.internal_energy_j == 0.0
                && records.len() < MAX_EQUIPMENT
                && records
                    .last_key_value()
                    .is_none_or(|(&last, _)| last < device.id),
            "invalid equipment candidate"
        );
        anyhow::ensure!(
            self.ledger.valid_for(records.values().chain([&device])),
            "industrial ledger does not match equipment"
        );
        self.revision = device.revision;
        self.next_equipment_id = next_id;
        records.insert(device.id, device);
        Ok(())
    }

    pub(super) fn commit_removal(
        &mut self,
        records: &mut BTreeMap<u64, Equipment>,
        id: u64,
        revision: u64,
    ) -> Result<()> {
        self.validate_revision(revision)?;
        let device = records.get(&id).context("equipment disappeared")?;
        anyhow::ensure!(
            device.id == id && device.is_empty(),
            "invalid equipment removal"
        );
        let after = records
            .iter()
            .filter_map(|(&key, old)| (key != id).then_some(old));
        anyhow::ensure!(
            self.ledger.valid_for(after),
            "industrial ledger does not match equipment"
        );

        records.remove(&id);
        self.revision = revision;
        Ok(())
    }

    /// Commit a changed device and optional exchange ledger as one validated transaction.
    pub(in crate::voxel) fn commit_device_ledger(
        &mut self,
        records: &mut BTreeMap<u64, Equipment>,
        device: Equipment,
        revision: u64,
        ledger: Option<ExchangeLedger>,
    ) -> anyhow::Result<()> {
        self.validate_revision(revision)?;
        anyhow::ensure!(
            device.valid() && device.revision == revision && records.contains_key(&device.id),
            "invalid equipment candidate"
        );
        let after = records
            .iter()
            .map(|(id, old)| if *id == device.id { &device } else { old });
        let old = &records[&device.id];
        anyhow::ensure!(
            same_installation(old, &device),
            "equipment identity changed"
        );
        if ledger.is_none() {
            anyhow::ensure!(
                old.utility == device.utility
                    && old.contents == device.contents
                    && old.internal_energy_j == device.internal_energy_j,
                "equipment control changed inventory"
            );
        }
        anyhow::ensure!(
            ledger.as_ref().unwrap_or(&self.ledger).valid_for(after),
            "industrial ledger does not match equipment"
        );

        records.insert(device.id, device);
        if let Some(ledger) = ledger {
            self.ledger = ledger;
        }
        self.revision = revision;
        Ok(())
    }

    pub(super) fn publish(
        &mut self,
        records: &mut BTreeMap<u64, Equipment>,
        ids: &[u64],
        outcome: industrial_commit::Outcome<ExchangeLedger>,
    ) -> bool {
        industrial_commit::publish(records, ids, &mut self.revision, &mut self.ledger, outcome)
    }

    pub(in crate::voxel) fn commit_pipe(
        &mut self,
        records: &mut BTreeMap<u64, Equipment>,
        bag: &mut PlayerInventory,
        devices: Vec<Equipment>,
    ) -> Result<(), &'static str> {
        pipe_laying::transaction::commit(
            records,
            &mut self.next_equipment_id,
            &mut self.revision,
            bag,
            devices,
        )
    }

    pub(in crate::voxel) fn set_assembly_structure(
        &mut self,
        structure: Vec<crate::assembly::Structure>,
    ) {
        self.assembly_structure = structure;
    }

    pub(super) fn restore_archive(&mut self, revision: u64, next_id: u64, ledger: ExchangeLedger) {
        self.revision = revision;
        self.next_equipment_id = next_id;
        self.ledger = ledger;
    }

    #[cfg(test)]
    pub(in crate::voxel) fn revision_for_test_mut(&mut self) -> &mut u64 {
        &mut self.revision
    }
    #[cfg(test)]
    pub(in crate::voxel) fn next_equipment_id_for_test_mut(&mut self) -> &mut u64 {
        &mut self.next_equipment_id
    }
    #[cfg(test)]
    pub(in crate::voxel) fn ledger_for_test_mut(&mut self) -> &mut ExchangeLedger {
        &mut self.ledger
    }
    #[cfg(test)]
    pub(in crate::voxel) fn interrupted_for_test(&self) -> bool {
        self.interrupted
    }
}

impl Default for IndustryState {
    fn default() -> Self {
        Self {
            revision: 0,
            interrupted: false,
            next_equipment_id: 1,
            ledger: ExchangeLedger::default(),
            assembly_structure: Vec::new(),
        }
    }
}
