//! Capture the operator's pose at execution, even for a distant build target.
use super::*;
use std::collections::VecDeque;

const STRIDE: f32 = 1.05;
pub(super) const BACKLOG: usize = 4;

#[derive(Clone, Copy)]
enum Action {
    Step = 7,
    Swing = 15,
    Construction = 21,
}

#[derive(Clone, Copy)]
pub(super) struct Sound {
    pub(super) tick: u64,
    pub(super) feet: [f32; 3],
    pub(super) grounded: bool,
    action: Action,
}

impl Sound {
    pub(super) fn strength(self) -> u8 {
        self.action as u8
    }
}

#[derive(Default)]
pub(in crate::voxel) struct Emitter {
    pub(super) walked: f32,
    pending: VecDeque<Sound>,
    // The three actions cover different sets of buckets.
    step_cursor: usize,
    swing_cursor: usize,
    construction_cursor: usize,
}

impl Emitter {
    pub(super) fn retain_fresh(&mut self, tick: u64) {
        self.pending.retain(|s| tick - s.tick < PERIOD);
    }

    pub(super) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(super) fn pop(&mut self) -> (Sound, &mut usize) {
        let sound = self.pending.pop_front().expect("scheduled emitter");
        let cursor = match sound.action {
            Action::Step => &mut self.step_cursor,
            Action::Swing => &mut self.swing_cursor,
            Action::Construction => &mut self.construction_cursor,
        };
        (sound, cursor)
    }
}

impl Player {
    fn emit(&mut self, tick: u64, action: Action) {
        let queue = &mut self.actions.noise.pending;
        if queue.len() == BACKLOG {
            queue.pop_front();
        }
        queue.push_back(Sound {
            tick,
            feet: self.character.body.position,
            grounded: self.character.body.grounded && !self.actions.flying,
            action,
        });
    }

    pub(in crate::voxel) fn footsteps(&mut self, before: [f32; 3], grounded: bool, tick: u64) {
        if self.actions.flying || !grounded || !self.character.body.grounded {
            self.actions.noise.walked = 0.;
            return;
        }
        let [x, _, z] = self.character.body.position;
        let travel = (x - before[0]).hypot(z - before[2]);
        if travel > 0.001 {
            self.actions.noise.walked += travel;
            if self.actions.noise.walked >= STRIDE {
                self.actions.noise.walked -= STRIDE;
                self.emit(tick, Action::Step);
            }
        }
    }

    pub(in crate::voxel) fn swing(&mut self, tick: u64) {
        self.emit(tick, Action::Swing);
    }

    pub(in crate::voxel) fn construction(&mut self, tick: u64) {
        self.emit(tick, Action::Construction);
    }

    #[cfg(test)]
    pub(in crate::voxel) fn pending_sounds(&self) -> usize {
        self.actions.noise.pending.len()
    }
}
