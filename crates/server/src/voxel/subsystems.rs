//! State owners for mutable world subsystems.
//!
//! Each owner keeps the records that are committed together and exposes them
//! through narrow transaction and snapshot APIs. Cross-domain code cannot
//! mutate the backing collections directly.

use super::*;
use crate::industry_data::ExchangeLedger;

#[derive(Debug, Default)]
pub(crate) struct GroundStore {
    items: Vec<GroundItem3d>,
    removed: Vec<u32>,
}

impl GroundStore {
    pub(crate) fn with_items(items: Vec<GroundItem3d>) -> Self {
        Self {
            items,
            removed: Vec::new(),
        }
    }

    pub(crate) fn items(&self) -> &[GroundItem3d] {
        &self.items
    }
    pub(crate) fn get(&self, index: usize) -> Option<&GroundItem3d> {
        self.items.get(index)
    }
    pub(crate) fn removed(&self) -> &[u32] {
        &self.removed
    }
    pub(crate) fn snapshot(&self) -> Vec<GroundItem3d> {
        self.items.clone()
    }

    pub(crate) fn replace_items(&mut self, items: Vec<GroundItem3d>) {
        self.items = items;
    }
    pub(crate) fn try_for_each_mut<E>(
        &mut self,
        mut f: impl FnMut(&mut GroundItem3d) -> Result<(), E>,
    ) -> Result<(), E> {
        for item in &mut self.items {
            f(item)?;
        }
        Ok(())
    }
    pub(crate) fn begin_step(&mut self) {
        self.removed.clear();
    }

    /// Execute the verified ownership transfer and record the actual removed ID
    /// only after the transfer succeeds.
    pub(crate) fn pickup(
        &mut self,
        inventory: &mut PlayerInventory,
        index: usize,
        limit: u32,
    ) -> anyhow::Result<Option<GroundItem3d>> {
        let result = ownership::pickup(inventory, &mut self.items, index, limit)
            .map_err(anyhow::Error::msg)?;
        if let Some(item) = &result {
            self.removed.push(item.id);
        }
        Ok(result)
    }

    #[cfg(test)]
    pub(crate) fn items_for_test(&self) -> &Vec<GroundItem3d> {
        &self.items
    }
    #[cfg(test)]
    pub(crate) fn items_for_test_mut(&mut self) -> &mut Vec<GroundItem3d> {
        &mut self.items
    }
}

#[derive(Debug)]
pub(crate) struct IndustryState {
    revision: u64,
    interrupted: bool,
    next_equipment_id: u64,
    ledger: ExchangeLedger,
    assembly_structure: Vec<crate::assembly::Structure>,
}

impl IndustryState {
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }
    pub(crate) fn next_equipment_id(&self) -> u64 {
        self.next_equipment_id
    }
    pub(crate) fn ledger(&self) -> ExchangeLedger {
        self.ledger.clone()
    }
    pub(crate) fn ledger_ref(&self) -> &ExchangeLedger {
        &self.ledger
    }
    pub(crate) fn assembly_structure(&self) -> &[crate::assembly::Structure] {
        &self.assembly_structure
    }
    pub(crate) fn interrupt(&mut self) {
        self.interrupted = true;
    }
    pub(crate) fn take_interrupted(&mut self) -> bool {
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
    pub(super) fn commit_device_ledger(
        &mut self,
        records: &mut std::collections::BTreeMap<u64, Equipment>,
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
            old.id == device.id
                && old.kind == device.kind
                && old.origin == device.origin
                && old.axis == device.axis
                && old.pipe_ends == device.pipe_ends
                && old.tank_size == device.tank_size
                && old.column_design == device.column_design,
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
        records: &mut std::collections::BTreeMap<u64, Equipment>,
        ids: &[u64],
        outcome: super::industrial_commit::Outcome<ExchangeLedger>,
    ) -> bool {
        super::industrial_commit::publish(
            records,
            ids,
            &mut self.revision,
            &mut self.ledger,
            outcome,
        )
    }

    pub(super) fn commit_pipe(
        &mut self,
        records: &mut std::collections::BTreeMap<u64, Equipment>,
        bag: &mut PlayerInventory,
        devices: Vec<Equipment>,
    ) -> Result<(), &'static str> {
        super::pipe_laying::transaction::commit(
            records,
            &mut self.next_equipment_id,
            &mut self.revision,
            bag,
            devices,
        )
    }

    pub(super) fn set_assembly_structure(&mut self, structure: Vec<crate::assembly::Structure>) {
        self.assembly_structure = structure;
    }

    pub(super) fn restore_archive(&mut self, revision: u64, next_id: u64, ledger: ExchangeLedger) {
        self.revision = revision;
        self.next_equipment_id = next_id;
        self.ledger = ledger;
    }

    #[cfg(test)]
    pub(crate) fn revision_for_test_mut(&mut self) -> &mut u64 {
        &mut self.revision
    }
    #[cfg(test)]
    pub(crate) fn next_equipment_id_for_test_mut(&mut self) -> &mut u64 {
        &mut self.next_equipment_id
    }
    #[cfg(test)]
    pub(crate) fn ledger_for_test_mut(&mut self) -> &mut ExchangeLedger {
        &mut self.ledger
    }
    #[cfg(test)]
    pub(crate) fn interrupted_for_test(&self) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::FIELD_SUPPLIES;

    fn pipe(id: u64, revision: u64, origin: [i32; 3]) -> Equipment {
        Equipment {
            id,
            revision,
            kind: EquipmentKind::Pipe,
            origin,
            axis: 0,
            pipe_ends: None,
            tank_size: None,
            column_design: None,
            utility: None,
            contents: vec![],
            internal_energy_j: 0.0,
            enabled: false,
            unit_enabled: false,
            opening: 1.0,
            pump_reversed: false,
            thermal: None,
            reading: None,
        }
    }

    #[test]
    fn pickup_failure_does_not_record_removed() {
        let item = GroundItem3d {
            instance: None,
            id: 7,
            position: [0.5, 1.0, 0.5],
            item_id: FIELD_SUPPLIES.into(),
        };
        let mut store = GroundStore::with_items(vec![item.clone()]);
        let mut bag = PlayerInventory::default();
        bag.slots.fill(Some(exa_protocol::InventoryEntry {
            instance: None,
            item_id: FIELD_SUPPLIES.into(),
            quantity: 64,
        }));
        let before = store.snapshot();
        assert_eq!(store.pickup(&mut bag, 0, 64).unwrap(), None);
        assert_eq!(store.snapshot(), before);
        assert!(store.removed().is_empty());
    }

    #[test]
    fn industry_rejected_commit_does_not_change_state() {
        let mut state = IndustryState::default();
        let mut records = std::collections::BTreeMap::new();
        let original = pipe(1, 0, [0, 1, 0]);
        records.insert(1, original.clone());
        let mut candidate_device = original.clone();
        candidate_device.revision = 1;
        candidate_device.opening = 0.5;
        let mut ledger = state.ledger();
        ledger.pump_work_j = 17.0;
        ledger.injected_moles = f64::NAN;
        assert!(state
            .commit_device_ledger(&mut records, candidate_device, 1, Some(ledger))
            .is_err());
        assert_eq!(state.revision(), 0);
        assert_eq!(state.ledger(), ExchangeLedger::default());
        assert_eq!(records.get(&1), Some(&original));
    }

    #[test]
    fn industry_device_and_ledger_commit_publishes_together() {
        let mut state = IndustryState::default();
        let mut records = std::collections::BTreeMap::new();
        let original = pipe(1, 0, [0, 1, 0]);
        records.insert(1, original.clone());
        let mut candidate = original;
        candidate.revision = 1;
        candidate.opening = 0.5;
        let ledger = ExchangeLedger {
            pump_work_j: 17.0,
            ..Default::default()
        };

        state
            .commit_device_ledger(&mut records, candidate.clone(), 1, Some(ledger.clone()))
            .unwrap();

        assert_eq!(state.revision(), 1);
        assert_eq!(state.ledger(), ledger);
        assert_eq!(records.get(&1), Some(&candidate));
    }

    #[test]
    fn equipment_set_rejects_before_touching_records_or_sequence() {
        let mut state = IndustryState::default();
        let mut records = std::collections::BTreeMap::new();
        for candidate in [
            pipe(2, 1, [2, 1, 0]),
            pipe(1, 2, [2, 1, 0]),
            pipe(1, 0, [2, 1, 0]),
            pipe(1, 1, [2, 0, 0]),
        ] {
            assert!(state.commit_placement(&mut records, candidate).is_err());
        }
        assert!(state.commit_removal(&mut records, 1, 1).is_err());

        assert!(records.is_empty());
        assert_eq!(state.revision(), 0);
        assert_eq!(state.next_equipment_id(), 1);
        assert_eq!(state.ledger(), ExchangeLedger::default());
    }

    #[test]
    fn equipment_set_add_and_remove_commit_revision_with_records() {
        let mut state = IndustryState::default();
        let mut records = std::collections::BTreeMap::new();
        let candidate = pipe(1, 1, [0, 1, 0]);
        state
            .commit_placement(&mut records, candidate.clone())
            .unwrap();
        assert_eq!(records.get(&1), Some(&candidate));
        assert_eq!(state.revision(), 1);
        assert_eq!(state.next_equipment_id(), 2);

        assert!(state.commit_removal(&mut records, 1, 3).is_err());
        assert_eq!(records.get(&1), Some(&candidate));
        assert_eq!(state.revision(), 1);
        state.commit_removal(&mut records, 1, 2).unwrap();
        assert!(records.is_empty());
        assert_eq!(state.revision(), 2);
        assert_eq!(state.next_equipment_id(), 2);
    }

    #[test]
    fn owner_rejects_exhausted_sequence_and_revision_even_without_world_preflight() {
        let max = i64::MAX as u64;
        let mut state = IndustryState {
            next_equipment_id: max,
            revision: max - 1,
            ..Default::default()
        };
        let mut records = BTreeMap::from([(1, pipe(1, 0, [0, 1, 0]))]);
        let before = records.clone();
        assert!(state
            .commit_placement(&mut records, pipe(max, max, [1, 1, 0]))
            .is_err());
        assert_eq!(records, before);
        assert_eq!(state.revision(), max - 1);
        assert_eq!(state.next_equipment_id(), max);
        state.revision = max;
        assert!(state.commit_removal(&mut records, 1, max + 1).is_err());
        assert_eq!(records, before);
        assert_eq!(state.revision(), max);
        assert_eq!(state.next_equipment_id(), max);
    }

    #[test]
    fn control_rejects_valid_but_changed_geometry_material_or_energy() {
        let mut state = IndustryState::default();
        let mut records = BTreeMap::new();
        let original = pipe(1, 1, [2, 1, 0]);
        state
            .commit_placement(&mut records, original.clone())
            .unwrap();
        let mut candidate = original.clone();
        candidate.revision = 2;
        let mut rerouted = candidate.clone();
        rerouted.pipe_ends = Some([0, 4]);
        let mut charged = candidate.clone();
        charged.contents.push(MaterialAmount {
            material: "game:water".into(),
            moles: 1.0,
        });
        let mut heated = candidate;
        heated.internal_energy_j = 1.0;
        for changed in [rerouted, charged, heated] {
            assert!(changed.valid());
            assert!(state
                .commit_device_ledger(&mut records, changed, 2, None)
                .is_err());
            assert_eq!(records.get(&1), Some(&original));
            assert_eq!(state.revision(), 1);
            assert_eq!(state.next_equipment_id(), 2);
            assert_eq!(state.ledger(), ExchangeLedger::default());
        }
    }
}
