//! Admit completed snapshots and recheck sleeping groups against live equipment.
use super::{industrial_commit, Equipment, Group, Input, Output, Runtime, Slot, VoxelWorld};
use exa_industry::power::PowerBudget;
use std::sync::Arc;

impl Runtime {
    pub(super) fn commit_completed(
        &mut self,
        world: &mut VoxelWorld,
        mut completed: Vec<Output>,
        mut power: Option<&mut PowerBudget>,
        equal: &mut Vec<bool>,
    ) {
        // Group keys come from authority-created tokens, never worker device output.
        completed.sort_unstable_by_key(|out| out.input.group.ids()[0]);
        for Output { input, result } in completed {
            let Some(slot) = self.slots.get_mut(&input.group.ids()[0]) else {
                continue;
            };
            /* Pass only an admitted worker result to the world.
             * Origin Rust: if !Arc::ptr_eq(&slot.group, &input.group) || !current(world, &input.devices) {
             *                 continue;
             *             }
             */
            let Some(result) = slot.current(world, &input.group, &input.devices, equal, result)
            else {
                continue;
            };
            let before = world.industry.revision();
            let ids = slot.group.ids();
            match result.and_then(|step| world.commit_flow(ids, step, power.as_deref_mut())) {
                Ok(true) if before == world.industry.revision() => {
                    // Only a successful, unchanged process step may sleep.
                    slot.idle = Some(input.devices);
                }
                Err(error) => {
                    world.pause_group(ids, &error);
                }
                _ => {}
            }
        }
    }
}

impl Slot {
    pub(super) fn next_input(
        &mut self,
        world: &VoxelWorld,
        equal: &mut Vec<bool>,
    ) -> Option<Input> {
        /* Check idle records against their owner group as well.
         * Origin Rust: if slot.idle.as_ref().is_some_and(|ds| current(world, ds)) {
         */
        if self
            .idle
            .as_ref()
            .is_some_and(|ds| self.current(world, &self.group, ds, equal, ()).is_some())
        {
            return None;
        }
        self.idle = None;
        let devices = self
            .group
            .ids()
            .iter()
            .map(|id| world.terrain.equipment[id].clone())
            .collect();
        Some(Input {
            group: self.group.clone(),
            devices,
        })
    }

    /* Feed native equipment equality and Arc identity into the verified membership scan.
     * Origin Rust: fn current(world: &VoxelWorld, input: &[Equipment]) -> bool {
     *     input
     *         .iter()
     *         .all(|d| world.terrain.equipment.get(&d.id) == Some(d))
     * }
     */
    fn current<T>(
        &self,
        world: &VoxelWorld,
        token: &Arc<Group>,
        input: &[Equipment],
        equal: &mut Vec<bool>,
        result: T,
    ) -> Option<T> {
        let same_group = Arc::ptr_eq(&self.group, token);
        equal.clear();
        equal.extend(
            input
                .iter()
                .map(|d| world.terrain.equipment.get(&d.id) == Some(d)),
        );
        industrial_commit::current(same_group, self.group.ids(), input, equal, result)
    }
}
