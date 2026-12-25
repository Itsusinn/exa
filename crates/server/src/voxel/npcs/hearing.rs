//! Transient action sounds. Capture the operator, never a client-proposed
//! target (possibly solid after placement, or the far end of a long pipe).
use super::*;
use std::collections::VecDeque;

const STRIDE: f32 = 1.05;
const STEP: u8 = 7;
const SWING: u8 = 15;
const BUILD: u8 = 21;
const SOURCES: usize = 8;
const READS: usize = 16_384;
const CANDIDATES: usize = 512;
const BACKLOG: usize = 4;
const LIFETIME: u64 = 32 * TICKS_PER_SECOND;

#[derive(Clone, Copy)]
struct Sound {
    tick: u64,
    feet: [f32; 3],
    grounded: bool,
    strength: u8,
}

#[derive(Default)]
pub(in crate::voxel) struct Emitter {
    walked: f32,
    pending: VecDeque<Sound>,
    // Rotate independently: a step and a build cover different buckets.
    cursors: [usize; 3],
}

impl Player {
    fn emit(&mut self, tick: u64, strength: u8) {
        let queue = &mut self.actions.noise.pending;
        if queue.len() == BACKLOG {
            queue.pop_front();
        }
        queue.push_back(Sound {
            tick,
            feet: self.character.body.position,
            grounded: self.character.body.grounded && !self.actions.flying,
            strength,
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
                self.emit(tick, STEP);
            }
        }
    }

    pub(in crate::voxel) fn swing(&mut self, tick: u64) {
        self.emit(tick, SWING);
    }

    pub(in crate::voxel) fn construction(&mut self, tick: u64) {
        self.emit(tick, BUILD);
    }

    #[cfg(test)]
    pub(in crate::voxel) fn pending_sounds(&self) -> usize {
        self.actions.noise.pending.len()
    }
}

struct Echo {
    point: Sighting,
    strength: u8,
}

#[derive(Default)]
pub(super) struct Hearing {
    echo: Option<Echo>,
    // A delayed batch must not restart an investigation we already resolved.
    dismissed: Option<u64>,
}

impl Hearing {
    fn record(&mut self, point: Sighting, strength: u8) {
        let key = |s: &Sighting, level| (s.tick, level, std::cmp::Reverse(s.player));
        if self.dismissed.is_some_and(|t| point.tick <= t)
            || self
                .echo
                .as_ref()
                .is_some_and(|old| key(&old.point, old.strength) >= key(&point, strength))
        {
            return;
        }
        self.echo = Some(Echo { point, strength });
    }

    pub(super) fn dismiss(&mut self, tick: u64) {
        self.echo = None;
        self.dismissed = Some(tick);
    }

    pub(super) fn investigate(
        &mut self,
        origin: [f32; 3],
        players: &HashMap<u32, Player>,
        tick: u64,
    ) -> Intent {
        if let Some(echo) = &self.echo {
            let last = &echo.point;
            if last.active(origin, players, tick, LIFETIME) {
                return Intent::Investigate {
                    point: last.point,
                    token: last.token.clone(),
                };
            }
            self.dismiss(last.tick);
        }
        Intent::Idle
    }
}

#[derive(Default, Debug)]
pub(super) struct Stats {
    sources: usize,
    reads: usize,
    candidates: usize,
    listeners: usize,
    heard: usize,
    exhausted: usize,
}

impl Sound {
    // Keep the actual chest as the acoustic origin. For airborne swings
    // or building, project the goal to the first known support below.
    fn goal(self, terrain: &Grid, stats: &mut Stats) -> Option<[f32; 3]> {
        if self.grounded {
            return Some(self.feet);
        }
        let [x, y, z] = self.feet.map(|v| v.floor() as i32);
        for drop in 1..=i32::from(self.strength) {
            if stats.reads == READS {
                break;
            }
            stats.reads += 1;
            match terrain.get([x, y - drop, z]) {
                AIR | WATER => continue,
                b if valid_block(b) => {
                    return Some([self.feet[0], (y - drop + 1) as f32, self.feet[2]])
                }
                _ => break,
            }
        }
        None
    }
}

impl Npcs {
    // Count by bucket length, not by iterating occupants. The circular
    // window advances by actual visits, even when an entire bucket is
    // vertically out of range. No dependence on HashMap iteration order.
    fn listeners(
        &self,
        source: [f32; 3],
        strength: u8,
        cursor: &mut usize,
        stats: &mut Stats,
    ) -> Vec<(Entity, [f32; 3])> {
        let radius = f32::from(strength);
        let [x0, z0] = cell(source.map(|v| v - radius));
        let [x1, z1] = cell(source.map(|v| v + radius));
        let buckets: Vec<_> = (x0..=x1)
            .flat_map(|x| (z0..=z1).map(move |z| [x, z]))
            .filter_map(|key| self.cells.get(&key))
            .collect();
        let total: usize = buckets.iter().map(|b| b.len()).sum();
        if total == 0 {
            return Vec::new();
        }
        let mut skip = *cursor % total;
        *cursor = skip;
        let mut remaining = total.min(CANDIDATES);
        let mut batch = Vec::new();
        let start = source.map(|v| v.floor() as i32);
        for bucket in buckets.iter().cycle() {
            if skip >= bucket.len() {
                skip -= bucket.len();
                continue;
            }
            for &handle in &bucket[skip..] {
                *cursor += 1;
                stats.candidates += 1;
                remaining -= 1;
                let ear = chest(self.npc(handle).body.position);
                let d: u32 = (0..3)
                    .map(|i| start[i].abs_diff(ear[i].floor() as i32))
                    .sum();
                if d < u32::from(strength) {
                    batch.push((handle, ear));
                }
                if remaining == 0 || batch.len() == acoustics::MAX_LISTENERS {
                    return batch;
                }
            }
            skip = 0;
        }
        batch
    }

    pub(super) fn listen(&mut self, players: &mut HashMap<u32, Player>, terrain: &Grid, tick: u64) {
        let mut stats = Stats::default();
        let mut emitters = VecDeque::new();
        for (&id, p) in players.iter_mut() {
            let queue = &mut p.actions.noise.pending;
            queue.retain(|s| tick - s.tick < PERIOD);
            if !queue.is_empty() && p.life_phase() == LifePhase::Alive {
                emitters.push_back(id);
            }
        }
        emitters
            .make_contiguous()
            .sort_unstable_by_key(|&id| (id <= self.last_emitter, id));
        while stats.sources < SOURCES && stats.reads < READS {
            let Some(id) = emitters.pop_front() else {
                break;
            };
            let p = players.get_mut(&id).unwrap();
            let sound = p.actions.noise.pending.pop_front().unwrap();
            if !p.actions.noise.pending.is_empty() {
                emitters.push_back(id);
            }
            let previous = self.last_emitter;
            self.last_emitter = id;
            stats.sources += 1;
            let source = chest(sound.feet);
            let cursor = &mut p.actions.noise.cursors[match sound.strength {
                STEP => 0,
                SWING => 1,
                _ => 2,
            }];
            let start = *cursor;
            let batch = self.listeners(source, sound.strength, cursor, &mut stats);
            if batch.is_empty() {
                continue;
            }
            let Some(goal) = sound.goal(terrain, &mut stats) else {
                continue;
            };
            let ears: Vec<_> = batch.iter().map(|&(_, ear)| ear).collect();
            stats.listeners += ears.len();
            let wave =
                acoustics::propagate(terrain, source, sound.strength, &ears, READS - stats.reads)
                    .expect("bounded listener batch");
            stats.reads += wave.reads;
            stats.exhausted += usize::from(wave.exhausted);
            // The next burst starts with the cut-off source and window.
            // Do not replay this sound or infer any unresolved arrivals.
            if wave.exhausted {
                self.last_emitter = previous;
                *cursor = start;
            }
            for (h, ear) in batch {
                if let Some(heard) = wave.heard_at(ear) {
                    stats.heard += 1;
                    self.world.query_one_mut::<&mut Hearing>(h).unwrap().record(
                        Sighting {
                            player: id,
                            token: p.actions.sight_token.clone(),
                            point: goal,
                            tick: sound.tick,
                        },
                        heard.strength,
                    );
                }
            }
        }
        #[cfg(test)]
        {
            self.noise_stats = stats;
        }
    }
}

#[cfg(test)]
mod tests;
