//! Transient hearing memory and per-tick round robin across living players.
use super::*;
use std::collections::VecDeque;

mod delivery;
mod emitter;

pub(in crate::voxel) use emitter::Emitter;
use emitter::Sound;

const SOURCES: usize = 8;
const READS: usize = 16_384;
const CANDIDATES: usize = 512;
const LIFETIME: u64 = 32 * TICKS_PER_SECOND;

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

impl Npcs {
    pub(super) fn listen(&mut self, players: &mut HashMap<u32, Player>, terrain: &Grid, tick: u64) {
        let mut stats = Stats::default();
        let mut emitters = VecDeque::new();
        for (&id, player) in players {
            player.actions.noise.retain_fresh(tick);
            if player.actions.noise.has_pending() && player.life_phase() == LifePhase::Alive {
                emitters.push_back((id, player));
            }
        }
        emitters
            .make_contiguous()
            .sort_unstable_by_key(|&(id, _)| (id <= self.last_emitter, id));
        while stats.sources < SOURCES && stats.reads < READS {
            let Some((id, player)) = emitters.pop_front() else {
                break;
            };
            self.listen_to(id, player, terrain, &mut stats);
            if player.actions.noise.has_pending() {
                emitters.push_back((id, player));
            }
        }
        #[cfg(test)]
        {
            self.noise_stats = stats;
        }
    }

    fn listen_to(&mut self, id: u32, player: &mut Player, terrain: &Grid, stats: &mut Stats) {
        stats.sources += 1;
        let (sound, cursor) = player.actions.noise.pop();
        // Consume the sound even if only some arrivals can be resolved.
        // Advance both rotations together only after a complete pass.
        let source = (id, &player.actions.sight_token);
        if let Some(next) = self.deliver(source, sound, *cursor, terrain, stats) {
            *cursor = next;
            self.last_emitter = id;
        }
    }
}

#[cfg(test)]
mod tests;
