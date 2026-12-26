//! Keep only the most recent roof grid. Submit updates with the view that consumes them.
use super::{Projection, Renderer};
use exa_client_runtime::weather::{self, SIDE};
use std::sync::atomic::{AtomicBool, Ordering};
use wgpu as w;

#[cfg(test)]
mod tests;

const LIMITS: [u32; 3] = [8192, 4096, 768];
pub(super) const BYTES: u64 = size_of::<[i32; SIDE * SIDE]>() as u64;
const _: () = assert!(SIDE == 33);

pub(super) struct Weather {
    source: Option<(u64, [i32; 2])>,
    heights: Box<[i32; SIDE * SIDE]>,
    dirty: AtomicBool,
    params: [f32; 8],
    counts: [u32; 3],
}

impl Default for Weather {
    fn default() -> Self {
        Self {
            source: None,
            heights: Box::new([-1; SIDE * SIDE]),
            dirty: AtomicBool::new(false),
            params: [0.; 8],
            counts: [0; 3],
        }
    }
}

impl Weather {
    pub(super) fn clear(&mut self) {
        self.source = None;
        self.params = [0.; 8];
        self.counts = [0; 3];
        *self.dirty.get_mut() = false;
    }

    fn sample(&mut self, frame: &weather::Projection<'_>) {
        let w = frame.weather;
        if ![w.snow, w.rain, w.wetness, w.wind, frame.weather_time]
            .into_iter()
            .all(f32::is_finite)
            || (w.rain <= 0. && w.snow <= 0. && w.wetness <= 0.)
        {
            self.clear();
            return;
        }
        let origin = frame.surface.origin;
        let key = (frame.sample_revision, origin);
        if self.source != Some(key) {
            self.heights.copy_from_slice(&frame.surface.heights);
            *self.dirty.get_mut() = true;
            self.source = Some(key);
        }
        self.params = [
            origin[0] as f32,
            origin[1] as f32,
            w.wind,
            frame.weather_time,
            w.wetness.clamp(0., 1.),
            w.rain.clamp(0., 1.),
            1.,
            f32::from(frame.water_daylight.is_some()),
        ];
        let rates = [w.rain, w.snow, w.rain];
        self.counts = std::array::from_fn(|i| {
            if rates[i] > 0. {
                frame.particles[i].min(LIMITS[i])
            } else {
                0
            }
        });
    }

    fn covers(&self, eye: [f32; 3]) -> bool {
        self.source.is_some_and(|(_, [x, z])| {
            (eye[0] - (x as f32 + 16.5))
                .abs()
                .max((eye[2] - (z as f32 + 16.5)).abs())
                <= 2.
        })
    }

    pub(super) fn prepare(
        &self,
        queue: &w::Queue,
        buffer: &w::Buffer,
        camera: &Projection,
        params: &mut [f32],
    ) -> [u32; 3] {
        if !self.covers(camera.eye.to_array()) {
            params.fill(0.);
            return [0; 3];
        }
        if self.dirty.swap(false, Ordering::Relaxed) {
            queue.write_buffer(buffer, 0, bytemuck::cast_slice(&self.heights[..]));
        }
        params.copy_from_slice(&self.params);
        self.counts
    }
}

pub(super) fn draw(pass: &mut w::RenderPass<'_>, pipeline: &w::RenderPipeline, counts: [u32; 3]) {
    if counts == [0; 3] {
        return;
    }
    pass.set_pipeline(pipeline);
    let mut start = 0;
    for (count, limit) in counts.into_iter().zip(LIMITS) {
        if count > 0 {
            pass.draw(0..6, start..start + count);
        }
        start += limit;
    }
}

impl Renderer {
    /// Use one driver per renderer and publish after each tick, including disconnects.
    pub fn set_weather(&mut self, frame: Option<&weather::Projection<'_>>) {
        self.lighting = frame.map(|p| p.sky).unwrap_or_default().into();
        match frame {
            Some(p) => {
                self.lighting.water[1] = p.water_daylight.unwrap_or(1.);
                self.lighting.water[2] = p.atmosphere.map_or(-1., |a| a.water_openness);
                self.weather.sample(p);
            }
            None => self.weather.clear(),
        }
    }
}
