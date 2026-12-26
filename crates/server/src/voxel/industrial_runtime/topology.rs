//! Retain a group's token and sleep state only while its membership and geometry match.
use super::{process, Runtime, Slot, VoxelWorld};
use std::sync::Arc;

impl Runtime {
    pub(super) fn refresh(&mut self, world: &mut VoxelWorld) -> bool {
        let records = &world.terrain.equipment;
        let hydraulic = records.values().filter(|d| !d.kind.is_utility());
        if self
            .slots
            .values()
            .map(|s| s.group.ids().len())
            .sum::<usize>()
            == hydraulic.clone().count()
            && self.slots.values().all(|s| s.group.matches_map(records))
        {
            return true;
        }
        let devices: Vec<_> = hydraulic.cloned().collect();
        let groups = match process::topology(&devices) {
            Ok(groups) => groups,
            Err(error) => {
                self.slots.clear();
                let ids: Vec<_> = devices.iter().map(|d| d.id).collect();
                world.pause_group(&ids, &error);
                return false;
            }
        };
        let mut previous = std::mem::take(&mut self.slots);
        for group in groups {
            let key = group.ids()[0];
            // Same members and port geometry imply the same links. A merge,
            // split or replacement always gets a fresh token.
            let slot = previous
                .remove(&key)
                .filter(|s| s.group.ids() == group.ids() && s.group.matches_map(records))
                .unwrap_or_else(|| Slot {
                    group: Arc::new(group),
                    idle: None,
                });
            self.slots.insert(key, slot);
        }
        true
    }
}
