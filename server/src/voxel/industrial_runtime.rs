//! Per-connected-component optimistic commits. The world revision still orders
//! wire snapshots and saves, but never invalidates an unrelated factory.
use super::*;
use crate::process::{self, FlowStep, Group};
use std::sync::Arc;

struct Slot {
    group: Arc<Group>,
    idle: Option<Vec<Equipment>>,
}

#[derive(Default)]
pub(crate) struct Runtime {
    slots: BTreeMap<u64, Slot>,
}

pub(crate) struct Input {
    group: Arc<Group>,
    devices: Vec<Equipment>,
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

/* Feed native equipment equality and Arc identity into the verified membership scan.
 * Origin Rust: fn current(world: &VoxelWorld, input: &[Equipment]) -> bool {
 *     input
 *         .iter()
 *         .all(|d| world.terrain.equipment.get(&d.id) == Some(d))
 * }
 */
fn current<T>(
    world: &VoxelWorld,
    group: &Arc<Group>,
    token: &Arc<Group>,
    input: &[Equipment],
    result: T,
) -> Option<T> {
    let same_group = Arc::ptr_eq(group, token);
    let equal: Vec<_> = input
        .iter()
        .map(|d| world.terrain.equipment.get(&d.id) == Some(d))
        .collect();
    industrial_commit::current(same_group, group.ids(), input, &equal, result)
}

impl Runtime {
    fn refresh(&mut self, world: &mut VoxelWorld) -> bool {
        let records = &world.terrain.equipment;
        if self
            .slots
            .values()
            .map(|s| s.group.ids().len())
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

    pub(crate) fn advance_online(
        &mut self,
        world: &mut VoxelWorld,
        completed: Vec<Output>,
    ) -> Vec<Input> {
        // A pending solve is speculative. Discard it without committing or launching more work.
        /* Discard all completed payloads before topology refresh when offline.
         * Origin Rust: if world.activity() == Activity::Paused {
         *             return vec![];
         *         }
         *         self.advance(world, completed)
         */
        let Some(completed) =
            industrial_commit::online_work(world.activity() != Activity::Paused, completed)
        else {
            return vec![];
        };
        self.advance(world, completed)
    }

    fn advance(&mut self, world: &mut VoxelWorld, completed: Vec<Output>) -> Vec<Input> {
        if !self.refresh(world) {
            return vec![];
        }
        for Output { input, result } in completed {
            let Some(slot) = self.slots.get_mut(&input.group.ids()[0]) else {
                continue;
            };
            /* Pass only an admitted worker result to the world.
             * Origin Rust: if !Arc::ptr_eq(&slot.group, &input.group) || !current(world, &input.devices) {
             *                 continue;
             *             }
             */
            let Some(result) = current(world, &slot.group, &input.group, &input.devices, result)
            else {
                continue;
            };
            let before = world.industry_revision;
            let succeeded = result.is_ok();
            if world.commit_group(input.group.ids(), result)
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
                /* Check idle records against their owner group as well.
                 * Origin Rust: if slot.idle.as_ref().is_some_and(|ds| current(world, ds)) {
                 */
                if slot
                    .idle
                    .as_ref()
                    .is_some_and(|ds| current(world, &slot.group, &slot.group, ds, ()).is_some())
                {
                    return None;
                }
                slot.idle = None;
                let devices = slot
                    .group
                    .ids()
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
    fn last_logout_discards_pending_work_until_next_login() {
        let mut w = VoxelWorld::fixture(17);
        w.terrain
            .equipment
            .insert(1, device(1, EquipmentKind::Tank, [0, 81, 0]));
        let mut rt = Runtime::default();
        let (tx, _rx) = mpsc::channel(64);
        w.register_player(1, tx.clone()).unwrap();
        let work = rt.advance_online(&mut w, vec![]);
        assert_eq!(work.len(), 1);
        w.unregister_player(1);
        let before = w.terrain.equipment[&1].clone();
        assert!(rt
            .advance_online(&mut w, work.into_iter().map(Input::solve).collect())
            .is_empty());
        assert_eq!(before, w.terrain.equipment[&1]);
        w.register_player(2, tx).unwrap();
        assert_eq!(rt.advance_online(&mut w, vec![]).len(), 1);
    }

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
        assert_eq!(resumed[0].group.ids(), [2]);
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

    #[test]
    fn replaced_token_or_changed_snapshot_cannot_even_publish_an_error() {
        let mut w = VoxelWorld::fixture(17);
        w.terrain
            .equipment
            .insert(1, device(1, EquipmentKind::Tank, [0, 81, 0]));
        let mut rt = Runtime::default();
        for case in 0..3 {
            let mut input = rt.advance(&mut w, vec![]).pop().unwrap();
            match case {
                0 => rt.slots.clear(), // Same IDs and geometry, fresh Arc.
                1 => input.devices.clear(),
                _ => input.devices[0].opening = 0.5, // Same ID and revision.
            }
            let records = w.terrain.equipment.clone();
            let ledger = w.industry_ledger.clone();
            let revision = w.industry_revision;
            let next = rt.advance(
                &mut w,
                vec![Output {
                    input,
                    result: Err("stale".into()),
                }],
            );
            assert_eq!(next.len(), 1);
            assert_eq!(w.industry_revision, revision);
            assert_eq!(w.industry_ledger, ledger);
            assert_eq!(w.terrain.equipment, records);
        }
    }

    #[test]
    fn group_publication_preserves_neighbors_and_pauses_only_diagnostics() {
        let mut w = VoxelWorld::fixture(17);
        for id in 1..=3 {
            w.terrain
                .equipment
                .insert(id, device(id, EquipmentKind::Tank, [id as i32 * 6, 81, 0]));
        }
        let neighbor = w.terrain.equipment[&2].clone();
        let ledger = w.industry_ledger.clone();
        let ids = [1, 3];
        let mut step = crate::process::solve(
            &[
                w.terrain.equipment[&1].clone(),
                w.terrain.equipment[&3].clone(),
            ],
            0.2,
        )
        .unwrap();
        step.devices.reverse();
        assert!(w.commit_group(&ids, Ok(step)));
        assert_eq!(w.terrain.equipment[&2], neighbor);
        let before = w.terrain.equipment.clone();
        let revision = w.industry_revision;
        let duplicate = FlowStep {
            devices: vec![before[&1].clone(); 2],
            pump_work_j: 0.0,
        };
        assert!(w.commit_group(&ids, Ok(duplicate)));
        assert_eq!(w.industry_revision, revision + 1);
        for id in ids {
            let mut actual = w.terrain.equipment[&id].clone();
            assert!(actual.reading.take().unwrap().status.contains("暂停"));
            actual.reading = before[&id].reading.clone();
            assert_eq!(actual, before[&id]);
        }
        assert_eq!(w.terrain.equipment[&2], neighbor);
        let paused = w.terrain.equipment.clone();
        assert!(!w.apply_industry_result(revision, Err("stale".into())));
        w.industry_revision = i64::MAX as u64;
        assert!(!w.commit_group(&ids, Err("exhausted".into())));
        assert_eq!(w.terrain.equipment, paused);
        assert_eq!(w.industry_ledger, ledger);
    }
}
