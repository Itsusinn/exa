//! The authoritative item list and the current step's removals advance together.
use crate::voxel::ownership;
use anyhow::Result;
use exa_model::PlayerInventory;
use exa_protocol::GroundItem3d;
use std::sync::OnceLock;

mod cells;

#[cfg(test)]
mod spatial_tests;

#[derive(Debug, Default)]
pub(in crate::voxel) struct GroundStore {
    items: Vec<GroundItem3d>,
    removed: Vec<u32>,
    cells: OnceLock<cells::Cells>,
}

impl GroundStore {
    pub(in crate::voxel) fn with_items(items: Vec<GroundItem3d>) -> Self {
        Self {
            items,
            ..Self::default()
        }
    }

    pub(in crate::voxel) fn items(&self) -> &[GroundItem3d] {
        &self.items
    }
    pub(in crate::voxel) fn get(&self, index: usize) -> Option<&GroundItem3d> {
        self.items.get(index)
    }
    pub(in crate::voxel) fn removed(&self) -> &[u32] {
        &self.removed
    }
    pub(in crate::voxel) fn snapshot(&self) -> Vec<GroundItem3d> {
        self.items.clone()
    }

    pub(in crate::voxel) fn replace_items(&mut self, items: Vec<GroundItem3d>) {
        self.cells.take();
        self.items = items;
    }
    pub(in crate::voxel) fn restore_instances<E>(
        &mut self,
        mut f: impl FnMut(&mut GroundItem3d) -> Result<(), E>,
    ) -> Result<(), E> {
        self.cells.take();
        for item in &mut self.items {
            f(item)?;
        }
        // Pay for sorting a large archive during restore, before the first tick.
        let _ = self.local_index();
        Ok(())
    }
    pub(in crate::voxel) fn begin_step(&mut self) {
        self.removed.clear();
    }

    /// Execute the verified ownership transfer and record the actual removed ID
    /// only after the transfer succeeds.
    pub(in crate::voxel) fn pickup(
        &mut self,
        inventory: &mut PlayerInventory,
        index: usize,
        limit: u32,
    ) -> anyhow::Result<Option<GroundItem3d>> {
        let result = ownership::pickup(inventory, &mut self.items, index, limit)
            .map_err(anyhow::Error::msg)?;
        if let Some(item) = &result {
            self.remove_from_index(item, index);
            self.removed.push(item.id);
        }
        Ok(result)
    }

    #[cfg(test)]
    pub(in crate::voxel) fn items_for_test(&self) -> &Vec<GroundItem3d> {
        &self.items
    }
    #[cfg(test)]
    pub(in crate::voxel) fn items_for_test_mut(&mut self) -> &mut Vec<GroundItem3d> {
        self.cells.take();
        &mut self.items
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::FIELD_SUPPLIES;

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
}
