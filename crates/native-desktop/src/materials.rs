//! Decode the embedded photo once per application. The device owns its uploaded texture.
use anyhow::{bail, Context, Result};
use exa_native_client::{input::Mode, settings::Features, Flow};
use exa_native_renderer::{
    gpu::{Draws, MaterialOptions},
    materials::Maps,
};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Instant,
};

#[cfg(feature = "window-check")]
mod audit;
#[cfg(feature = "window-check")]
pub use audit::FirstWorld;
#[cfg(test)]
mod tests;

pub struct Materials {
    options: MaterialOptions,
    job: Job,
}

enum Job {
    Pending(Receiver<Result<Maps>>, Instant),
    Installed,
    Failed(String),
    DeviceError(String),
}

impl Job {
    fn start(load: impl FnOnce() -> Result<Maps> + Send + 'static) -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        // Bounded work holds no host resources. Drop the receiver on exit without waiting for decoding.
        let worker = thread::Builder::new()
            .name("exa-materials".into())
            .spawn(move || {
                let _ = tx.try_send(load());
            });
        Self::from_worker(worker.map(|_| rx))
    }

    fn from_worker(worker: std::io::Result<Receiver<Result<Maps>>>) -> Self {
        match worker {
            Ok(rx) => Self::Pending(rx, Instant::now()),
            Err(error) => Self::failed(
                anyhow::Error::new(error).context("Could not start surface material thread"),
            ),
        }
    }

    fn failed(error: anyhow::Error) -> Self {
        let message =
            format!("Photo surface unavailable, retaining procedural material. {error:#}");
        eprintln!("{message}");
        Self::Failed(message)
    }

    // Call only for a new device. Pending results are device independent and generation failures are final.
    fn new_device(&mut self, start: impl FnOnce() -> Self) {
        if matches!(self, Self::Installed) {
            *self = start();
        }
    }
}

impl Materials {
    pub fn new(features: &Features) -> Self {
        Self {
            options: options(features),
            job: Job::start(Maps::load),
        }
    }

    pub fn options(&self) -> MaterialOptions {
        self.options
    }

    pub fn new_device(&mut self) {
        self.job.new_device(|| Job::start(Maps::load));
    }

    /// Install on the main thread. Propagate upload errors through graphics handling and never resubmit the data.
    pub fn prepare(
        &mut self,
        flow: Flow,
        mode: Mode,
        install: impl FnOnce(&Maps, MaterialOptions) -> Result<()>,
    ) -> Result<bool> {
        if matches!(flow, Flow::Stopping | Flow::Exited) {
            return Ok(matches!(self.job, Job::Installed));
        }
        if let Job::Pending(rx, start) = &self.job {
            let result = match rx.try_recv() {
                Err(TryRecvError::Empty) => return Ok(false),
                Err(TryRecvError::Disconnected) => {
                    Err(anyhow::anyhow!("Surface material thread exited early"))
                }
                Ok(result) => result.context("Failed to generate surface material"),
            };
            let waited = start.elapsed();
            self.job = match result {
                Ok(maps) => match install(&maps, self.options) {
                    Ok(()) => {
                        eprintln!("Installed photo surface after {waited:?} from launch to retrieval, drawing still unverified");
                        Job::Installed
                    }
                    Err(error) => {
                        Job::DeviceError(format!("Failed to install surface material. {error:#}"))
                    }
                },
                Err(error) => Job::failed(error),
            };
        }
        match &self.job {
            Job::Failed(message) if flow == Flow::World && mode == Mode::Virtual => {
                bail!("{message}")
            }
            Job::DeviceError(message) => bail!("{message}"),
            Job::Installed => Ok(true),
            _ => Ok(false),
        }
    }
}

fn options(features: &Features) -> MaterialOptions {
    MaterialOptions {
        enabled: true,
        v4: features.v4,
        vegetation: features.vegetation,
        ..Default::default()
    }
}

/// Use opaque terrain stats only from this device and the same encode_with_items call.
pub struct SurfaceFrame {
    ready: bool,
    photo: usize,
    solid: usize,
}

impl SurfaceFrame {
    pub fn new(ready: bool, draws: &Draws) -> Self {
        Self {
            ready,
            photo: draws.photo,
            solid: draws.solid,
        }
    }

    /// Check only the surface requirement. The host checks near terrain, frame count and timeout.
    pub fn allow_shot(&self, flow: Flow, demo: bool) -> Result<bool> {
        if flow != Flow::World {
            return Ok(flow == Flow::Home);
        }
        if self.ready && self.photo > 0 && self.solid > 0 {
            return Ok(true);
        }
        if cfg!(feature = "window-check") && !demo {
            bail!("Missing photo surface at single-player readback request");
        }
        if self.ready && self.solid > 0 {
            bail!("Installed photo surface but opaque terrain bypassed the photo pipeline");
        }
        Ok(false)
    }

    pub fn log(&self, present: u64) {
        eprintln!(
            "Frame {present} surface ready {}, procedural fallback {}, photo draws {}, opaque draws {}",
            self.ready,
            self.solid > self.photo,
            self.photo,
            self.solid
        );
    }
}
