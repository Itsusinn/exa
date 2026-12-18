//! Per-connected-component optimistic commits. The world revision still orders
//! wire snapshots and saves, but never invalidates an unrelated factory.
use super::*;
use crate::process::{self, FlowStep, Group};
use std::sync::Arc;

struct Slot {
    group: Arc<Group>,
    idle: Option<Vec<EquipmentSnapshot>>,
}

#[derive(Default)]
pub(crate) struct Runtime {
    slots: BTreeMap<u64, Slot>,
}

pub(crate) struct Input {
    group: Arc<Group>,
    devices: Vec<EquipmentSnapshot>,
}

pub(crate) struct Output {
    input: Input,
    result: Result<FlowStep, String>,
}

impl Input {
    pub(crate) fn solve(self) -> Output {
        let result = std::panic::catch_unwind(|| self.group.solve(&self.devices, 0.2))
            .unwrap_or_else(|_| {
                Err("industrial worker panicked; previous inventory preserved".into())
            });
        Output {
            input: self,
            result,
        }
    }
}

fn current(world: &VoxelWorld, input: &[EquipmentSnapshot]) -> bool {
    input
        .iter()
        .all(|d| world.terrain.equipment.get(&d.id) == Some(d))
}

impl Runtime {
    fn refresh(&mut self, world: &mut VoxelWorld) -> bool {
        let records = &world.terrain.equipment;
        if self
            .slots
            .values()
            .map(|s| s.group.ids.len())
            .sum::<usize>()
            == records.len()
            && self.slots.values().all(|s| s.group.matches_map(records))
        {
            return true;
        }
        let groups = match process::topology(&records.values().cloned().collect::<Vec<_>>()) {
            Ok(groups) => groups,
            Err(error) => {
                self.slots.clear();
                world.apply_industry_result(world.industry_revision, Err(error));
                return false;
            }
        };
        let mut previous = std::mem::take(&mut self.slots);
        for group in groups {
            let key = group.ids[0];
            // Same members and port geometry imply the same links. A merge,
            // split or replacement always gets a fresh token.
            let slot = previous
                .remove(&key)
                .filter(|s| s.group.ids == group.ids && s.group.matches_map(records))
                .unwrap_or_else(|| Slot {
                    group: Arc::new(group),
                    idle: None,
                });
            self.slots.insert(key, slot);
        }
        true
    }

    pub(crate) fn advance(&mut self, world: &mut VoxelWorld, completed: Vec<Output>) -> Vec<Input> {
        if !self.refresh(world) {
            return vec![];
        }
        for Output { input, result } in completed {
            let Some(slot) = self.slots.get_mut(&input.group.ids[0]) else {
                continue;
            };
            if !Arc::ptr_eq(&slot.group, &input.group) || !current(world, &input.devices) {
                continue;
            }
            let before = world.industry_revision;
            let succeeded = result.is_ok();
            if world.commit_group(&input.group.ids, result)
                && succeeded
                && before == world.industry_revision
            {
                // Deterministic steady state. Wake on any input or topology change.
                slot.idle = Some(input.devices);
            }
        }
        self.slots
            .values_mut()
            .filter_map(|slot| {
                if slot.idle.as_ref().is_some_and(|ds| current(world, ds)) {
                    return None;
                }
                slot.idle = None;
                let devices = slot
                    .group
                    .ids
                    .iter()
                    .map(|id| world.terrain.equipment[id].clone())
                    .collect();
                Some(Input {
                    group: slot.group.clone(),
                    devices,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembly::tests::device;

    #[test]
    fn unrelated_edits_do_not_discard_results_and_steady_groups_sleep() {
        let mut w = VoxelWorld::fixture(17);
        for (id, x) in [(1, 0), (2, 20)] {
            w.terrain
                .equipment
                .insert(id, device(id, EquipmentKind::Tank, [x, 81, 0]));
        }
        let mut rt = Runtime::default();
        let work = rt.advance(&mut w, vec![]);
        assert_eq!(work.len(), 2);
        let unchanged = work[1].group.clone();
        w.terrain.equipment.get_mut(&1).unwrap().revision += 1;
        w.industry_revision += 1;
        w.terrain
            .equipment
            .insert(3, device(3, EquipmentKind::Tank, [-20, 81, 0]));
        let next = rt.advance(&mut w, work.into_iter().map(Input::solve).collect());
        assert!(w.terrain.equipment[&1].reading.is_none());
        assert!(w.terrain.equipment[&2].reading.is_some());
        assert!(Arc::ptr_eq(&unchanged, &rt.slots[&2].group));
        let next = rt.advance(&mut w, next.into_iter().map(Input::solve).collect());
        assert!(rt
            .advance(&mut w, next.into_iter().map(Input::solve).collect())
            .is_empty());
        w.terrain.equipment.get_mut(&2).unwrap().revision += 1;
        let resumed = rt.advance(&mut w, vec![]);
        assert_eq!(resumed.len(), 1);
        assert_eq!(resumed[0].group.ids, [2]);
    }

    #[test]
    fn joining_pipes_rejects_both_old_groups_even_without_device_edits() {
        let mut w = VoxelWorld::fixture(17);
        for (id, x) in [(1, 0), (2, 2)] {
            w.terrain
                .equipment
                .insert(id, device(id, EquipmentKind::Pipe, [x, 81, 0]));
        }
        let mut rt = Runtime::default();
        let work = rt.advance(&mut w, vec![]);
        assert_eq!(work.len(), 2);
        w.terrain
            .equipment
            .insert(3, device(3, EquipmentKind::Pipe, [1, 81, 0]));
        let merged = rt.advance(&mut w, work.into_iter().map(Input::solve).collect());
        assert_eq!(merged.len(), 1);
        assert!(w.terrain.equipment.values().all(|d| d.reading.is_none()));
        w.terrain.equipment.remove(&3);
        let split = rt.advance(&mut w, merged.into_iter().map(Input::solve).collect());
        assert_eq!(split.len(), 2);
        assert!(w.terrain.equipment.values().all(|d| d.reading.is_none()));
    }
}
