//! Project weather once per Controller::tick. The main thread mixes at the output rate and the device consumes PCM.
#[cfg(windows)]
mod device;
mod feedback;
mod queue;
#[cfg(test)]
pub(crate) mod tests;

use anyhow::Result;
use exa_native_client::{
    audio::{Cue, Mixer},
    input::Mode,
    weather::{Driver, Options, Projection},
    Controller, Flow, Frame,
};
use feedback::Feedback;
use std::{
    path::Path,
    time::{Duration, Instant},
};

fn open_mixer(exe: Option<&Path>, rate: u32) -> std::io::Result<Mixer> {
    if let Some(dir) = exe.and_then(Path::parent) {
        let bank = dir.join("audio");
        if bank.try_exists()? {
            return Mixer::load(bank, rate, 1);
        }
    }
    Mixer::bundled(rate, 1)
}

// Mix up to 50 ms ahead. Skip missed audio after a long frame causes underflow.
fn ahead(rate: u32) -> usize {
    (rate / 20) as usize
}

struct Playback {
    writer: queue::Writer,
    memory: Option<queue::Reader>,
    mixer: Mixer,
    rate: u32,
}

impl Playback {
    fn memory() -> Result<Self> {
        let rate = 48_000;
        let (writer, reader) = queue::channel(ahead(rate));
        Self::new(writer, Some(reader), rate)
    }

    fn new(writer: queue::Writer, memory: Option<queue::Reader>, rate: u32) -> Result<Self> {
        let mixer = open_mixer(std::env::current_exe().ok().as_deref(), rate)?;
        Ok(Self {
            writer,
            memory,
            mixer,
            rate,
        })
    }

    fn fill(&mut self, delta: f32) {
        let target = ahead(self.rate);
        if let Some(reader) = &mut self.memory {
            // Virtual input follows the same path without requesting a system device.
            let mut discard = [0.; 512];
            let mut frames = target.min((delta * self.rate as f32).round() as usize);
            while frames != 0 {
                let count = frames.min(discard.len() / 2);
                reader.render(&mut discard[..count * 2], 2, |v| v);
                frames -= count;
            }
        }
        let mut pcm = [[0.; 2]; 256];
        let mut needed = target.saturating_sub(self.writer.len());
        while needed != 0 {
            let count = needed.min(pcm.len());
            self.mixer.mix(&mut pcm[..count]);
            self.writer.push(&pcm[..count]);
            needed -= count;
        }
    }
}

#[derive(PartialEq, Eq)]
struct Source {
    flow: Flow,
    generation: u64,
    connection: Option<u64>,
    player: u32,
    life: u32,
    ready: bool,
    dead: bool,
}

impl Source {
    fn read(frame: &Frame<'_>) -> Self {
        let world = frame.world;
        Self {
            flow: frame.flow,
            generation: frame.generation,
            connection: frame.frontier_source,
            player: world.player_id,
            life: world.survival.as_ref().map_or(0, |s| s.life.generation),
            ready: frame.flow == Flow::World
                && world.ready
                && (frame.demo || frame.frontier_source.is_some()),
            dead: world.dead(),
        }
    }
}

pub(crate) struct Sound {
    driver: Driver,
    playback: Option<Playback>,
    #[cfg(windows)]
    device: Option<device::Session>,
    native: bool,
    retry: Instant,
    source: Option<Source>,
    feedback: Feedback,
    settings: Option<(bool, f32, bool)>,
}

impl Sound {
    pub(crate) fn new(mode: Mode) -> Self {
        Self {
            driver: Driver::default(),
            playback: None,
            #[cfg(windows)]
            device: None,
            native: mode == Mode::Native && !cfg!(any(test, feature = "window-check")),
            retry: Instant::now(),
            source: None,
            feedback: Feedback::default(),
            settings: None,
        }
    }

    fn poll(&mut self) -> Result<Option<Playback>> {
        #[cfg(windows)]
        {
            if self.native && self.device.is_none() {
                self.device = Some(device::Session::start()?);
            }
            if let Some(device) = &mut self.device {
                return device.poll();
            }
        }
        if self.playback.is_some() || self.native {
            return Ok(None);
        }
        Playback::memory().map(Some)
    }

    fn recover(&mut self) {
        if Instant::now() < self.retry {
            return;
        }
        match self.poll() {
            Ok(Some(playback)) => self.playback = Some(playback),
            Ok(None) => {}
            Err(e) => {
                self.playback = None;
                #[cfg(windows)]
                {
                    self.device = None;
                }
                eprintln!("Audio output unavailable, muted until retry in 5 seconds. {e:#}");
                self.retry = Instant::now() + Duration::from_secs(5);
            }
        }
    }

    /// Apply focus loss, suspension and shutdown immediately without waiting for another tick.
    pub(crate) fn silence(&mut self) {
        if let Some(p) = &mut self.playback {
            p.writer.clear();
            p.mixer.configure(false, 0., false);
        }
        self.feedback = Feedback::default();
        self.settings = None;
    }

    fn sync(&mut self, source: Source, options: Options<'_>) {
        let settings = (
            options.focused,
            options.settings.world_gain(options.features),
            options.settings.ui_sound,
        );
        let switched = self.source.as_ref() != Some(&source);
        if switched || self.settings != Some(settings) {
            if let Some(p) = &mut self.playback {
                p.writer.clear();
                if switched && !source.ready {
                    p.mixer.reset();
                }
                p.mixer.configure(settings.0, settings.1, settings.2);
            }
            self.feedback = Feedback::default();
            self.settings = Some(settings);
            self.source = Some(source);
        }
    }

    /// Call after menu actions commit. Apply settings and disconnects without advancing weather.
    pub(crate) fn event(
        &mut self,
        frame: &Frame<'_>,
        options: Options<'_>,
        cue: Option<Cue>,
        now_ms: u64,
    ) {
        self.sync(Source::read(frame), options);
        if !matches!(frame.flow, Flow::Stopping | Flow::Exited) {
            if let (Some(p), Some(cue)) = (&mut self.playback, cue) {
                p.mixer.cue(cue, now_ms);
            }
        }
    }

    /// Share this projection with the current frame. Keep the same clock when audio is unavailable.
    pub(crate) fn present(
        &mut self,
        game: &Controller,
        options: Options<'_>,
        delta: f32,
        now_ms: u64,
    ) -> Option<Projection<'_>> {
        let frame = game.frame();
        let source = Source::read(&frame);
        let playing = source.ready && !source.dead && !options.menu_visible && options.focused;
        if matches!(frame.flow, Flow::Stopping | Flow::Exited) {
            self.silence();
            if frame.flow == Flow::Exited {
                self.playback = None;
                #[cfg(windows)]
                {
                    self.device = None;
                }
            }
        } else if options.focused {
            self.recover();
        }
        self.sync(source, options);
        let projection = self.driver.present(
            game,
            options,
            delta,
            self.playback.as_mut().map(|p| &mut p.mixer),
        );
        let cue = if playing {
            self.feedback.observe(&frame)
        } else {
            self.feedback = Feedback::default();
            None
        };
        if let Some(p) = &mut self.playback {
            if let Some(cue) = cue {
                p.mixer.cue(cue, now_ms);
            }
            if options.focused && !matches!(frame.flow, Flow::Stopping | Flow::Exited) {
                p.fill(delta);
            }
        }
        projection
    }
}
