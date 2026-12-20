//! D1b records. Keep ID vectors and scalar observations until after the final drain.
use serde::Serialize;
use std::time::{Instant, SystemTime};

#[derive(Clone, Copy, Serialize)]
pub struct Anchor {
    before_us: u64,
    unix_us: u64,
    after_us: u64,
}

pub fn anchor(start: Instant) -> Anchor {
    let before_us = start.elapsed().as_micros() as u64;
    let utc = SystemTime::now();
    let after_us = start.elapsed().as_micros() as u64;
    let unix_us = utc
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64;
    Anchor {
        before_us,
        unix_us,
        after_us,
    }
}

#[derive(Default)]
pub struct UploadMeter {
    pub origin: Option<Instant>,
    pub calls: usize,
    pub bytes: u64,
    pub us: u64,
}

impl UploadMeter {
    pub fn write(&mut self, size: u64, call: impl FnOnce()) {
        if let Some(origin) = self.origin {
            let before = origin.elapsed().as_micros();
            call();
            self.us += (origin.elapsed().as_micros() - before) as u64;
        } else {
            call();
        }
        self.calls += 1;
        self.bytes += size;
    }
}

#[derive(Serialize)]
pub struct Pass {
    pub pass: usize,
    pub begin: Anchor,
    pub end: Anchor,
    pub closed: Anchor,
    pub reset: Anchor,
    pub batches: usize,
    pub steps: usize,
    pub uploads: usize,
    pub released: usize,
    pub upload_triangles: usize,
    pub gallery_instances: usize,
    pub empty: usize,
    pub close: Vec<usize>,
    pub remaining_ids: usize,
    pub remaining_objects: usize,
}

#[derive(Serialize)]
pub struct Row {
    pub terrain_layout: exa_render_wgpu::TerrainLayout,
    pub upload_bytes: u64,
    pub pass: usize,
    pub tick: u32,
    pub session: u32,
    pub batch: usize,
    pub eye: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub upload: Vec<usize>,
    pub empty: usize,
    pub release: Vec<usize>,
    pub visible: Vec<usize>,
    pub visible_objects: usize,
    pub gallery_instances: usize,
    pub upload_triangles: usize,
    pub visible_triangles: usize,
    pub submitted: Vec<usize>,
    pub draw_frame: usize,
    pub draw_calls: usize,
    pub primitives: usize,
    pub start_us: u64,
    pub ready_us: u64,
    pub upload_api_us: u64,
    pub upload_api_calls: usize,
    pub switched_us: u64,
    pub published_us: u64,
    pub checked_us: u64,
    pub pre_draw_us: u64,
    pub encoded_us: u64,
    pub submit_us: u64,
    pub post_draw_us: u64,
    pub end_us: u64,
    pub gpu_done_us: Option<u64>,
    #[cfg(all(windows, feature = "window"))]
    pub presentation: crate::window::Presentation,
}
