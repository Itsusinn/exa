//! Desktop intent is independent of controller flow. Keep pumping until the controller exits.
use crate::gpu::Shot;
use anyhow::{bail, Result};
use exa_client_runtime::{input::Mode, settings::Capture, Flow};
use std::time::Instant;

pub(super) enum Exit {
    Running,
    Closing,
    Failed(anyhow::Error),
}

impl Exit {
    pub fn closing(&self) -> bool {
        !matches!(self, Self::Running)
    }

    pub fn failed(&self) -> bool {
        matches!(self, Self::Failed(_))
    }

    // Menu and check drivers issue the controller request themselves.
    pub fn observe(&mut self, requested: bool) {
        if requested && !self.closing() {
            *self = Self::Closing;
        }
    }

    pub fn fail(&mut self, error: anyhow::Error) {
        if !self.failed() {
            *self = Self::Failed(error);
        }
    }

    pub fn save_failed(&mut self, mode: Mode) -> Result<()> {
        // The controller returned home. Re-arm close for a manual retry or the error handler.
        if let Self::Failed(error) = std::mem::replace(self, Self::Running) {
            return Err(error.context("local save failed during shutdown"));
        }
        if mode == Mode::Virtual {
            bail!("local save failed during shutdown");
        }
        Ok(())
    }
}

/// Count only presentations in the requested scene. Once armed, retry until actual readback.
pub(super) struct Screenshot {
    pub target: Flow,
    pub deadline: Instant,
    path: std::path::PathBuf,
    remaining: u16,
}

impl Screenshot {
    pub fn new(capture: Capture, start: Instant) -> Self {
        Self {
            target: if capture.wait_for_world {
                Flow::World
            } else {
                Flow::Home
            },
            deadline: start + Capture::TIMEOUT,
            path: capture.path,
            remaining: capture.frames.saturating_sub(1),
        }
    }

    pub fn presented(&mut self, flow: Flow) {
        if flow == self.target {
            self.remaining = self.remaining.saturating_sub(1);
        }
    }

    pub fn shot(&self, flow: Flow) -> Option<Shot> {
        (flow == self.target && self.remaining == 0).then(|| Shot {
            path: self.path.clone(),
            deadline: self.deadline,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_save_reopens_native_input_and_preserves_the_first_fatal_error() {
        let mut exit = Exit::Running;
        exit.observe(true);
        exit.observe(false);
        assert!(exit.closing());
        exit.save_failed(Mode::Native).unwrap();
        assert!(!exit.closing());
        exit.fail(anyhow::anyhow!("device lost"));
        exit.observe(true);
        exit.fail(anyhow::anyhow!("second fault"));
        let error = exit.save_failed(Mode::Native).unwrap_err();
        assert_eq!(error.root_cause().to_string(), "device lost");
        assert!(Exit::Closing.save_failed(Mode::Virtual).is_err());
    }

    #[test]
    fn pending_capture_retries_the_same_frame_target_without_restarting_the_deadline() {
        let start = Instant::now();
        let mut pending = Screenshot::new(
            Capture {
                path: "test.png".into(),
                frames: 2,
                wait_for_world: true,
            },
            start,
        );
        pending.presented(Flow::Entering);
        assert!(pending.shot(Flow::World).is_none());
        pending.presented(Flow::World);
        for _ in 0..2 {
            assert!(pending.shot(Flow::Home).is_none());
            assert_eq!(
                pending.shot(Flow::World).unwrap().deadline,
                start + Capture::TIMEOUT
            );
            pending.presented(Flow::World);
        }
    }
}
