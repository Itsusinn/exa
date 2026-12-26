//! Desktop owns the publication and the device owns uploads. When skipping draws retire only invalid worlds.
use anyhow::{ensure, Context, Result};
use exa_client_runtime::render::View;
use exa_renderer::{
    gpu::{ItemDraws, ItemUploads},
    ground::{Ground, Work},
};
use std::time::Instant;

#[cfg(test)]
mod tests;

pub struct GroundScene {
    #[cfg(feature = "window-check")]
    pub ring: crate::check::drops::ring::Ring,
    pub actors: exa_renderer::actors::Actors,
    projection: Ground,
    start: Instant,
    seconds: f64,
    handoff: Option<Handoff>,
}

// An encoded draw always belongs to this frame's validated upload.
struct Handoff {
    uploaded: ItemUploads,
    encoded: Option<ItemDraws>,
}

impl GroundScene {
    pub fn new(start: Instant) -> Self {
        Self {
            actors: exa_renderer::actors::Actors::default(),
            #[cfg(feature = "window-check")]
            ring: Default::default(),
            projection: Ground::default(),
            start,
            seconds: 0.,
            handoff: None,
        }
    }

    /// Revoke the frame handoff so device recreation can upload the same publication in full.
    pub fn invalidate(&mut self) {
        self.handoff = None;
    }

    /// Run after every Controller tick including minimization, pause, disconnect and exit.
    pub fn tick(&mut self, frame: &View<'_>, now: Instant) -> Work {
        self.invalidate();
        // Use global time for batches. The renderer timestamps individual arrivals on first successful handoff.
        self.seconds = self
            .seconds
            .max(now.saturating_duration_since(self.start).as_secs_f64());
        self.projection.update(frame)
    }

    /// Consume each action once, even on frames without a drawable surface.
    pub fn sample(
        &mut self,
        game: &mut exa_client_runtime::Controller,
        now: Instant,
        elapsed: f32,
        motion: bool,
    ) {
        let gesture = game.take_gesture().filter(|_| motion);
        let feedback = game.take_feedback();
        let captured = game.capture() == exa_client_runtime::input::Capture::Captured;
        let f = game.render();
        self.tick(&f, now);
        if let Some(camera) = game.camera() {
            self.actors
                .update_view(&f, camera.eye, elapsed, captured, gesture);
            self.actors
                .interactions(camera, game.block_hint(), feedback, motion);
        } else {
            self.actors.clear();
        }
    }

    pub fn projection(&self) -> &Ground {
        &self.projection
    }

    pub fn seconds(&self) -> f64 {
        self.seconds
    }

    /// Check after each tick and texture acquisition. Drop old resources as soon as the world closes.
    /// Wait for a texture before queuing world uploads to avoid accumulating writes while minimized.
    pub fn upload(
        &mut self,
        acquired: bool,
        update: impl FnOnce(&Ground, f64) -> Result<ItemUploads>,
    ) -> Result<()> {
        if self.handoff.is_some() || (!acquired && self.projection.published()) {
            return Ok(());
        }
        let work = update(&self.projection, self.seconds).context("Ground item update failed")?;
        ensure!(
            (work.drops, work.bags) == (self.projection.len(), self.projection.remains().len()),
            "Ground item upload count differs from current publication"
        );
        self.handoff = Some(Handoff {
            uploaded: work,
            encoded: None,
        });
        Ok(())
    }

    pub fn record(&mut self, draws: ItemDraws) -> Result<()> {
        let handoff = self
            .handoff
            .as_mut()
            .context("Ground items not handed off")?;
        handoff.encoded = None;
        let work = &handoff.uploaded;
        ensure!(
            (draws.drops, draws.bags) == (work.drops, work.bags),
            "Ground item draw count differs from current upload"
        );
        handoff.encoded = Some(draws);
        Ok(())
    }

    /// The presentation callback checks frame position and workload. Encoding proves neither visibility nor GPU completion.
    pub fn stats(&self) -> Option<(&ItemUploads, &ItemDraws)> {
        let handoff = self.handoff.as_ref()?;
        Some((&handoff.uploaded, handoff.encoded.as_ref()?))
    }
}
