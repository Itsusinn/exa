//! Native stereo mixing. World gain affects ambience and footsteps. UI sound is independent. Mute on blur.
//!
//! [Mixer::bundled] decodes 22 embedded WAVs. [Mixer::load] accepts a complete
//! external bank in the same format. On focus or settings changes call
//! [Mixer::configure]. Call [Mixer::present] before [Mixer::cue] each frame.
//! Pass None at the main menu, when disconnected or before readiness. Keep world ambience in game menus and on death.
//!
//! One thread owns the mixer. Hosts can queue bounded premixed PCM for the device.
//! Flush queued PCM on blur or session change. Mixing never touches windows, devices, worlds or system volume.
mod pcm;
mod spatial;
mod world;

use pcm::{Bank, Voice};
pub use spatial::{Actor, Footstep, Spatial};
use std::{io, path::Path};
use world::Environment;

/// Supply the displayed world time in seconds and local environment samples with intensities in 0..=1.
#[derive(Clone, Copy, Default)]
pub struct Weather {
    pub seconds: f64,
    pub exposure: f32,
    pub wind: f32,
    pub water: f32,
    pub forest: f32,
    pub rain: f32,
    pub snow: f32,
}

/// Supply only ready roaming or connected worlds. Keep camera and foot positions separate.
#[derive(Clone, Copy, Default)]
pub struct World<'a> {
    pub generation: u64,
    pub life_generation: u32,
    pub player_id: u32,
    pub menu_visible: bool,
    pub dead: bool,
    pub body: [f32; 3],
    pub grounded: bool,
    pub flying: bool,
    /// Known ground block ID or an empty string for unknown terrain.
    pub floor_id: &'a str,
    pub weather: Weather,
    /// Pass None without camera or actor snapshots.
    pub spatial: Option<Spatial<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Click,
    Item,
    Hit,
}

#[derive(Default)]
struct Interface {
    voice: Voice,
    next_ms: u64,
}

pub struct Mixer {
    bank: Bank,
    ratio: f64,
    environment: Environment,
    steps: spatial::Steps,
    ui: Interface,
    gain: f32,
    ui_enabled: bool,
    identity: Option<(u64, u32, u32)>,
    menu: bool,
    dead: bool,
}

impl Mixer {
    /// Call outside the audio callback. A fixed seed reproduces ambient offsets, footsteps and bird variations.
    pub fn load(root: impl AsRef<Path>, sample_rate: u32, seed: u64) -> io::Result<Self> {
        Self::open(Some(root.as_ref()), sample_rate, seed)
    }

    /// Use the original clips without accessing the filesystem.
    pub fn bundled(sample_rate: u32, seed: u64) -> io::Result<Self> {
        Self::open(None, sample_rate, seed)
    }

    fn open(root: Option<&Path>, sample_rate: u32, seed: u64) -> io::Result<Self> {
        if !(8_000..=384_000).contains(&sample_rate) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "output rate must be between 8000 and 384000 Hz",
            ));
        }
        Ok(Self {
            bank: Bank::load(root)?,
            ratio: pcm::RATE as f64 / sample_rate as f64,
            environment: Environment::new(seed),
            steps: spatial::Steps::default(),
            ui: Interface::default(),
            gain: 0.0,
            ui_enabled: false,
            identity: None,
            menu: true,
            dead: false,
        })
    }

    /// Pass configured world_gain (zero when muted or EXA_V7=0) and ui_sound.
    /// Stay muted until configured. Apply focus loss immediately.
    pub fn configure(&mut self, focused: bool, world_gain: f32, ui_sound: bool) {
        let gain = if focused { unit(world_gain) } else { 0.0 };
        if self.gain > 0.0 && gain == 0.0 {
            self.stop_world();
        }
        self.gain = gain;
        self.ui_enabled = focused && ui_sound;
        if !self.ui_enabled {
            self.ui = Interface::default();
        }
    }

    fn stop_world(&mut self) {
        self.environment.reset();
        self.steps = spatial::Steps::default();
    }

    /// Clear tails and stride history on exit or host replacement while keeping user settings.
    pub fn reset(&mut self) {
        self.stop_world();
        self.identity = None;
        self.menu = true;
        self.dead = false;
        self.ui = Interface::default();
    }

    /// Use actual frame seconds. Skip missed footsteps on long frames and page actors only during this call.
    pub fn present(&mut self, world: Option<World<'_>>, delta: f32) {
        let identity = world.map(|w| (w.generation, w.life_generation, w.player_id));
        if self.identity != identity {
            self.reset();
            self.identity = identity;
        }
        let Some(w) = world else {
            return;
        };
        if w.dead && !self.dead {
            self.ui = Interface::default();
        }
        self.dead = w.dead;
        self.menu = w.menu_visible;
        if self.gain == 0.0 {
            return;
        }
        let delta = if delta.is_finite() { delta } else { 0.0 };
        self.environment.present(&self.bank, &w, delta);
        self.steps
            .present(if w.dead { None } else { w.spatial }, delta);
    }

    /// Supply one-shot UI events for panels, buttons, item selection, item changes and damage with monotonic milliseconds.
    /// Return whether a cue played. Damage interrupts items and clicks. Other cues wait 75 ms and cannot interrupt damage.
    pub fn cue(&mut self, cue: Cue, now_ms: u64) -> bool {
        if !self.ui_enabled || (cue == Cue::Hit && (self.menu || self.dead)) {
            return false;
        }
        if now_ms < self.ui.next_ms
            && (cue != Cue::Hit || self.ui.voice.clip == pcm::UI + Cue::Hit as usize)
        {
            return false;
        }
        let index = pcm::UI + cue as usize;
        let duration = (self.bank.samples(index).len() as u64 * 1000).div_ceil(pcm::RATE as u64);
        self.ui.next_ms = now_ms.saturating_add(75.max(duration));
        self.ui.voice = Voice::start(index, 0.1, 1.0);
        true
    }

    /// Report tracked zombies and active spatial footsteps, limited to 16 and 3 respectively.
    pub fn spatial_counts(&self) -> (usize, usize) {
        self.steps.counts()
    }

    /// Sample one actor in isolation without advancing its playback cursor.
    /// None means that the actor is no longer tracked.
    pub fn footstep(&self, id: u32) -> Option<Footstep> {
        self.steps.footstep(id, &self.bank, self.ratio, self.gain)
    }

    /// Overwrite the entire stereo PCM buffer in [-1, 1] with up to ten voices.
    /// Linear in requested frames without locking, file reads or heap allocation.
    pub fn mix(&mut self, out: &mut [[f32; 2]]) {
        out.fill([0.0; 2]);
        self.environment.mix(&self.bank, self.ratio, self.gain, out);
        self.steps.mix(&self.bank, self.ratio, self.gain, out);
        self.ui.voice.mix(&self.bank, self.ratio, [1.0; 2], out);
        for frame in out {
            for sample in frame {
                *sample = sample.clamp(-1.0, 1.0);
            }
        }
    }
}

fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn finite(position: [f32; 3]) -> bool {
    position.iter().all(|v| v.is_finite())
}

fn travel(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[cfg(test)]
mod tests;
