//! Desktop owns the publication and the device owns uploads. When skipping draws retire only invalid worlds.
use anyhow::{ensure, Context, Result};
use exa_native_client::render::View;
use exa_native_renderer::{
    gpu::{ItemDraws, ItemUploads},
    ground::{Ground, Work},
};
use std::time::Instant;

#[cfg(test)]
mod tests;

pub struct GroundScene {
    #[cfg(feature = "window-check")]
    pub ring: crate::check::drops::ring::Ring,
    pub actors: exa_native_renderer::actors::Actors,
    projection: Ground,
    start: Instant,
    seconds: f64,
    uploaded: Option<ItemUploads>,
    encoded: Option<ItemDraws>,
}

impl GroundScene {
    pub fn new(start: Instant) -> Self {
        Self {
            actors: exa_native_renderer::actors::Actors::default(),
            #[cfg(feature = "window-check")]
            ring: Default::default(),
            projection: Ground::default(),
            start,
            seconds: 0.,
            uploaded: None,
            encoded: None,
        }
    }

    /// Revoke the frame handoff so device recreation can upload the same publication in full.
    pub fn invalidate(&mut self) {
        self.uploaded = None;
        self.encoded = None;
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
        game: &mut exa_native_client::Controller,
        now: Instant,
        elapsed: f32,
        motion: bool,
    ) {
        let gesture = game.take_gesture().filter(|_| motion);
        let feedback = game.take_feedback();
        let captured = game.capture() == exa_native_client::input::Capture::Captured;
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
        if self.uploaded.is_some() || (!acquired && self.projection.published()) {
            return Ok(());
        }
        let work = update(&self.projection, self.seconds).context("Ground item update failed")?;
        ensure!(
            (work.drops, work.bags) == (self.projection.len(), self.projection.remains().len()),
            "Ground item upload count differs from current publication"
        );
        self.uploaded = Some(work);
        Ok(())
    }

    pub fn record(&mut self, draws: ItemDraws) -> Result<()> {
        self.encoded = None;
        let work = self
            .uploaded
            .as_ref()
            .context("Ground items not handed off")?;
        ensure!(
            (draws.drops, draws.bags) == (work.drops, work.bags),
            "Ground item draw count differs from current upload"
        );
        self.encoded = Some(draws);
        Ok(())
    }

    /// The presentation callback checks frame position and workload. Encoding proves neither visibility nor GPU completion.
    pub fn stats(&self) -> Option<(&ItemUploads, &ItemDraws)> {
        Some((self.uploaded.as_ref()?, self.encoded.as_ref()?))
    }
}
