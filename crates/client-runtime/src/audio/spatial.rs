//! Estimate footfalls from displayed positions only. Do not infer paths, pursuit or wall attenuation.
use super::pcm::{self, Voice};
use super::{finite, travel};

const RANGE: f32 = 15.0;
const IDLE: f64 = 0.35;
const TRACKS: usize = 16;
const PAGE: usize = 512;
const VOICES: usize = 3;

/// The peak covers the next 256 stereo frames at the current listener position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Footstep {
    Quiet,
    Heavy(f32),
    Scuff(f32),
}

/// Project Actor3d rows directly. Track only living actors of kind 1.
#[derive(Clone, Copy, Default)]
pub struct Actor {
    pub id: u32,
    pub kind: u8,
    pub hp: i32,
    pub position: [f32; 3],
}

/// Borrow only during present. Update revision for changed actors or contents. Refresh listener and expiry on repeats.
/// Yaw in radians starts at -Z and turns toward +X. Use the actual camera position for ear.
#[derive(Clone, Copy)]
pub struct Spatial<'a> {
    pub ear: [f32; 3],
    pub yaw: f32,
    pub revision: u64,
    pub len: usize,
    pub row: &'a dyn Fn(usize) -> Actor,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum Stride {
    #[default]
    Heavy,
    Scuff,
}

#[derive(Clone, Copy, Default)]
struct Track {
    id: u32,
    row: usize,
    position: [f32; 3],
    moved_at: f64,
    distance: f32,
    next: Stride,
}

#[derive(Clone, Copy, Default)]
struct Candidate {
    row: usize,
    actor: Actor,
    range_sq: f32,
}

#[derive(Default)]
struct Strike {
    owner: u32,
    stride: Stride,
    position: [f32; 3],
    voice: Voice,
    pan: [f32; 2],
}

#[derive(Default)]
pub(super) struct Steps {
    tracks: [Track; TRACKS],
    count: usize,
    strikes: [Strike; VOICES],
    cursor: usize,
    revision: Option<u64>,
    clock: f64,
    ear: [f32; 3],
}

fn squared([x, y, z]: [f32; 3]) -> f32 {
    x * x + y * y + z * z
}

impl Steps {
    pub fn present(&mut self, scene: Option<Spatial<'_>>, dt: f32) {
        let Some(scene) =
            scene.filter(|s| finite(s.ear) && s.yaw.is_finite() && dt > 0.0 && dt <= 0.25)
        else {
            *self = Self::default();
            return;
        };
        if self.revision.is_some() && squared(travel(scene.ear, self.ear)) > 4.0 {
            *self = Self::default();
        }
        self.ear = scene.ear;
        self.clock += dt as f64;
        for track in &mut self.tracks[..self.count] {
            if self.clock - track.moved_at > IDLE
                || squared(travel(track.position, self.ear)) >= RANGE * RANGE
            {
                stop(&mut self.strikes, track.id);
                track.distance = 0.0;
            }
        }
        if self.revision != Some(scene.revision) {
            self.revision = Some(scene.revision);
            self.refresh(scene);
        }
        // Keep footfalls at their origin. Listener motion changes pan and attenuation even with unchanged snapshots.
        let (sin, cos) = scene.yaw.sin_cos();
        for strike in &mut self.strikes {
            if !strike.voice.playing {
                continue;
            }
            let offset = travel(strike.position, self.ear);
            let distance = squared(offset).sqrt();
            if distance >= RANGE {
                strike.voice.playing = false;
                continue;
            }
            let side =
                ((offset[0] * cos + offset[2] * sin) / distance.max(f32::EPSILON)).clamp(-1.0, 1.0);
            let level = 1.0 - distance / RANGE;
            strike.pan = [
                level * (0.5 - 0.5 * side).sqrt(),
                level * (0.5 + 0.5 * side).sqrt(),
            ];
        }
    }

    fn refresh(&mut self, scene: Spatial<'_>) {
        if self.cursor >= scene.len || scene.len <= PAGE {
            self.cursor = 0;
        }
        let end = self.cursor.saturating_add(PAGE).min(scene.len);
        let mut nearest = [Candidate::default(); TRACKS];
        let mut count = 0;
        let mut consider = |row, actor: Actor| {
            let range_sq = squared(travel(actor.position, scene.ear));
            if actor.kind != 1
                || actor.hp <= 0
                || !range_sq.is_finite()
                || range_sq >= RANGE * RANGE
            {
                return;
            }
            let index = nearest[..count].partition_point(|c| c.range_sq <= range_sq);
            if index == TRACKS {
                return;
            }
            count = (count + 1).min(TRACKS);
            nearest.copy_within(index..count - 1, index + 1);
            nearest[index] = Candidate {
                row,
                actor,
                range_sq,
            };
        };
        let old = &self.tracks[..self.count];
        // Revisit off-page actors only at matching rows and IDs so distant pages can accumulate stride.
        for t in old {
            if t.row < scene.len && !(self.cursor..end).contains(&t.row) {
                let actor = (scene.row)(t.row);
                if actor.id == t.id {
                    consider(t.row, actor);
                }
            }
        }
        for row in self.cursor..end {
            consider(row, (scene.row)(row));
        }
        self.cursor = end;

        let mut next = [Track::default(); TRACKS];
        for (dest, c) in next.iter_mut().zip(&nearest[..count]) {
            let actor = c.actor;
            *dest = old
                .iter()
                .find(|t| t.id == actor.id)
                .copied()
                .unwrap_or(Track {
                    id: actor.id,
                    position: actor.position,
                    moved_at: self.clock,
                    ..Track::default()
                });
            dest.row = c.row;
        }
        for t in old {
            if !next[..count].iter().any(|n| n.id == t.id) {
                stop(&mut self.strikes, t.id);
            }
        }
        self.tracks = next;
        self.count = count;
        for (track, c) in self.tracks[..count].iter_mut().zip(nearest) {
            track.advance(c.actor.position, self.clock, &mut self.strikes);
        }
    }

    pub fn mix(&mut self, bank: &pcm::Bank, ratio: f64, gain: f32, out: &mut [[f32; 2]]) {
        for s in &mut self.strikes {
            s.voice.mix(bank, ratio, s.pan.map(|x| x * gain), out);
        }
    }

    pub(super) fn footstep(
        &self,
        id: u32,
        bank: &pcm::Bank,
        ratio: f64,
        gain: f32,
    ) -> Option<Footstep> {
        self.tracks[..self.count].iter().find(|t| t.id == id)?;
        let Some(strike) = self
            .strikes
            .iter()
            .find(|s| s.owner == id && s.voice.playing)
        else {
            return Some(Footstep::Quiet);
        };
        let mut voice = strike.voice;
        let mut out = [[0.; 2]; 256];
        voice.mix(bank, ratio, strike.pan.map(|x| x * gain), &mut out);
        let peak = out.iter().flatten().map(|v| v.abs()).fold(0., f32::max);
        Some(match strike.stride {
            Stride::Heavy => Footstep::Heavy(peak),
            Stride::Scuff => Footstep::Scuff(peak),
        })
    }

    pub fn counts(&self) -> (usize, usize) {
        (
            self.count,
            self.strikes.iter().filter(|s| s.voice.playing).count(),
        )
    }
}

fn stop(strikes: &mut [Strike], id: u32) {
    for s in strikes {
        if s.owner == id {
            s.voice.playing = false;
        }
    }
}

impl Track {
    fn advance(&mut self, pos: [f32; 3], clock: f64, strikes: &mut [Strike]) {
        if pos == self.position {
            return;
        }
        let [x, y, z] = travel(pos, self.position);
        self.position = pos;
        let elapsed = clock - self.moved_at;
        self.moved_at = clock;
        let metres = x.hypot(z);
        if elapsed > IDLE || y.abs() > 0.001 || metres > 1.344 * elapsed as f32 + 0.10 {
            stop(strikes, self.id);
            self.distance = 0.0;
            return;
        }
        self.distance += metres;
        let (stride, next) = match self.next {
            Stride::Heavy => (0.94, Stride::Scuff),
            Stride::Scuff => (0.71, Stride::Heavy),
        };
        if self.distance < stride {
            return;
        }
        self.distance -= stride;
        stop(strikes, self.id);
        // Allocate by distance. Drop excess sounds but alternate the gait to avoid replay bursts.
        if let Some(slot) = strikes.iter_mut().find(|s| !s.voice.playing) {
            slot.owner = self.id;
            slot.position = pos;
            slot.stride = self.next;
            slot.voice = match self.next {
                Stride::Scuff => Voice::start(pcm::SAND + 1, 0.14, 0.71),
                Stride::Heavy => Voice::start(pcm::STONE, 0.18, 0.60),
            };
        }
        self.next = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_first_and_alternating_even_when_pool_is_full() {
        let mut steps = Steps::default();
        for revision in 0..=37 {
            let row = |i: usize| Actor {
                id: i as u32,
                hp: 1,
                kind: 1,
                position: [10.0 - 0.25 * i as f32, 0.0, revision as f32 * 1.344 / 30.0],
            };
            steps.present(
                Some(Spatial {
                    ear: [0.0; 3],
                    yaw: 0.0,
                    revision,
                    len: 32,
                    row: &row,
                }),
                1.0 / 30.0,
            );
            assert_eq!(steps.count, 16);
            assert_eq!(steps.tracks[0].id, 31);
            assert_eq!(steps.tracks[15].id, 16);
            if revision < 21 {
                assert_eq!(steps.counts().1, 0);
                continue;
            }
            assert_eq!(steps.counts().1, 3);
            let (clip, pitch) = if revision < 37 {
                (pcm::STONE, 0.60)
            } else {
                (pcm::SAND + 1, 0.71)
            };
            for (i, s) in steps.strikes.iter().enumerate() {
                assert_eq!(s.owner, 31 - i as u32);
                assert_eq!((s.voice.clip, s.voice.pitch), (clip, pitch));
            }
            assert_eq!(
                steps.tracks[15].next,
                if revision < 37 {
                    Stride::Scuff
                } else {
                    Stride::Heavy
                }
            );
        }
    }
}
