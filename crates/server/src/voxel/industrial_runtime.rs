//! Per-connected-component optimistic commits. The world revision still orders
//! wire snapshots and saves, but never invalidates an unrelated factory.
use super::*;
use crate::process::{self, FlowStep, Group};
use std::sync::Arc;

mod dispatch;
mod topology;
mod water;

pub(super) const STEP_SECONDS: f64 = 0.2;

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
        let result = std::panic::catch_unwind(|| self.group.solve(&self.devices, STEP_SECONDS))
            .unwrap_or_else(|_| {
                Err("industrial worker panicked; previous inventory preserved".into())
            });
        Output {
            input: self,
            result,
        }
    }
}

impl Runtime {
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
        if world.industry.take_interrupted() {
            // Drop all tokens. Even a late result cannot match a new session.
            self.slots.clear();
        }
        if !self.refresh(world) {
            return vec![];
        }
        // A malformed grid must fail closed for loads, but cannot block passive flow.
        let mut power = if world.mode == GameMode::Survival {
            industry::power::budget(world).ok()
        } else {
            None
        };
        let water = water::Step::begin(world);
        // Reuse capacity across completed and sleeping groups for this dispatch only.
        let mut equal = Vec::new();
        self.commit_completed(world, completed, power.as_mut(), &mut equal);
        // All admitted hydraulic results have spent their power. Water updates
        // must precede the next snapshots or they would invalidate every solve.
        if let Some(step) = water {
            step.advance(world, power.as_mut());
        }
        self.slots
            .values_mut()
            .filter_map(|slot| slot.next_input(world, &mut equal))
            .collect()
    }
}

#[cfg(test)]
mod tests;
