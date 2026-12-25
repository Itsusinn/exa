mod native;
pub use native::verify_desktop;
use native::Window;

use crate::{
    gpu::{self, Gpu, Renderer},
    offscreen,
    reference::View,
    scene::Scene,
    Attachments, Destination,
};
use anyhow::{bail, ensure, Context, Result};
use exa_render_scene::Package;
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};
use wgpu::{self as w, CurrentSurfaceTexture as Current, PresentMode, TextureUsages as T};

pub fn run(
    start: Instant,
    gpu: &Gpu,
    package: &Package,
    check: bool,
    bench: bool,
    output: &Path,
) -> Result<Value> {
    let viewport = package.manifest().viewport;
    let window = Window::new(viewport)?;
    let mut target = Swapchain::new(start, gpu, &window, viewport, check)?;
    ensure!(
        !bench || (!check && target.config.present_mode == PresentMode::Immediate),
        "benchmark requires Immediate and no readback"
    );
    let mut result = crate::replay(
        start,
        gpu,
        package,
        crate::Options {
            capture: false,
            probe: false,
            bench,
        },
        output,
        &mut target,
    )?;
    let expected = result["batches"].as_u64().context("batch count")? + if check { 3 } else { 0 };
    target.counts.complete(expected)?;
    let graphics = &mut result["graphics"];
    let config = &target.config;
    graphics["presentation"] = json!(true);
    graphics["color"] = json!(format!("{:?}", config.format));
    graphics["vsync"] = json!(config.present_mode != PresentMode::Immediate);
    graphics["max_fps"] = json!(0);
    graphics["surface"] = json!({
        "capabilities":target.capabilities,
        "usage":format!("{:?}",config.usage),"color_space":format!("{:?}",config.color_space),
        "alpha":format!("{:?}",config.alpha_mode),"present_mode":format!("{:?}",config.present_mode),
        "desired_maximum_frame_latency":config.desired_maximum_frame_latency,
        "queue_count":1,"immediate_supported":target.immediate
    });
    ensure!(window.size()? == viewport);
    result["window"] = json!({
        "desktop":verify_desktop()?,"activated":false,"size_events":window.size_events(),
        "configurations":target.configurations,"retries":target.retries,
        "presented":target.counts.presented,"submitted":target.counts.submitted,"acquired":target.counts.acquired,
        "skipped_batches":0,"scanout":null,"display_drops":null,
        "diagnostic_frames":if check {3} else {0},
    });
    drop(target);
    gpu.check()?;
    let close_us = start.elapsed().as_micros();
    window.close()?;
    result["window"]["exit"] = json!({"close_us":close_us,"destroyed_us":start.elapsed().as_micros(),
        "wm_close":true,"wm_destroy":true,"wm_quit":true,"is_window":false});
    Ok(result)
}

struct Swapchain<'a> {
    start: Instant,
    window: &'a Window,
    surface: w::Surface<'a>,
    config: w::SurfaceConfiguration,
    depth: w::TextureView,
    capabilities: String,
    immediate: bool,
    configurations: Vec<Value>,
    retries: usize,
    counts: Counts,
    reconfigure: bool,
}

#[derive(Default)]
struct Counts {
    acquired: u64,
    submitted: u64,
    presented: u64,
}

impl Counts {
    fn complete(&self, expected: u64) -> Result<()> {
        ensure!(
            self.acquired == expected && self.submitted == expected && self.presented == expected,
            "incomplete window frame sequence"
        );
        Ok(())
    }

    fn acquire(&mut self) -> Result<()> {
        self.complete(self.presented)?;
        self.acquired += 1;
        Ok(())
    }
}

fn choose_mode(modes: &[PresentMode]) -> Result<PresentMode> {
    [
        PresentMode::Immediate,
        PresentMode::Mailbox,
        PresentMode::Fifo,
    ]
    .into_iter()
    .find(|mode| modes.contains(mode))
    .context("no compatible present mode")
}

fn depth(gpu: &Gpu, [width, height]: [u32; 2]) -> w::TextureView {
    gpu.device
        .create_texture(&w::TextureDescriptor {
            label: Some("window depth"),
            size: w::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: gpu::DEPTH,
            usage: T::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}

impl<'a> Swapchain<'a> {
    fn new(
        start: Instant,
        gpu: &Gpu,
        window: &'a Window,
        size: [u32; 2],
        check: bool,
    ) -> Result<Self> {
        let surface = window.surface(gpu)?;
        let caps = surface.get_capabilities(&gpu.adapter);
        let mut config = surface
            .get_default_config(&gpu.adapter, size[0], size[1])
            .context("incompatible Vulkan adapter")?;
        config.format = caps
            .formats
            .iter()
            .copied()
            .find(|f| {
                matches!(
                    f,
                    w::TextureFormat::Bgra8UnormSrgb | w::TextureFormat::Rgba8UnormSrgb
                )
            })
            .context("no 8-bit sRGB swapchain")?;
        config.present_mode = choose_mode(&caps.present_modes)?;
        config.alpha_mode = *caps.alpha_modes.first().context("no alpha mode")?;
        if check {
            config.usage |= T::COPY_SRC;
        }
        ensure!(
            caps.usages.contains(config.usage),
            "surface lacks {:?}",
            config.usage
        );
        let mut target = Self {
            start,
            window,
            surface,
            config,
            depth: depth(gpu, size),
            capabilities: format!("{caps:?}"),
            immediate: caps.present_modes.contains(&PresentMode::Immediate),
            configurations: Vec::new(),
            retries: 0,
            counts: Counts::default(),
            reconfigure: false,
        };
        target.configure(gpu, "initial")?;
        Ok(target)
    }

    fn configure(&mut self, gpu: &Gpu, reason: &str) -> Result<()> {
        let begin = self.start.elapsed().as_micros();
        let size = [self.config.width, self.config.height];
        ensure!(self.window.size()? == size && !size.contains(&0));
        if !self.configurations.is_empty() {
            self.depth = depth(gpu, size);
        }
        self.surface.configure(&gpu.device, &self.config);
        gpu.check()?;
        ensure!(self.surface.get_configuration().as_ref() == Some(&self.config));
        self.configurations.push(json!({"reason":reason,"size":size,"start_us":begin,"end_us":self.start.elapsed().as_micros()}));
        self.reconfigure = false;
        Ok(())
    }
}

pub struct Acquired<'a> {
    texture: w::SurfaceTexture,
    window: &'a Window,
    start: Instant,
    counts: &'a mut Counts,
    evidence: Presentation,
}

#[derive(serde::Serialize)]
pub struct Presentation {
    begin_us: u128,
    acquire_us: u128,
    acquired_us: u128,
    size: [u32; 2],
    generation: usize,
    suboptimal: bool,
    retries: Vec<&'static str>,
    present_us: u128,
    returned_us: u128,
    ordinal: u64,
}

impl Acquired<'_> {
    pub fn present(mut self, gpu: &Gpu, _submission: w::SubmissionIndex) -> Result<Presentation> {
        self.counts.submitted += 1;
        let size = [self.texture.texture.width(), self.texture.texture.height()];
        ensure!(self.window.size()? == size, "client changed during frame");
        let call = self.start.elapsed().as_micros();
        gpu.queue.present(self.texture);
        let returned = self.start.elapsed().as_micros();
        gpu.check()?;
        self.counts.presented += 1;
        self.evidence.present_us = call;
        self.evidence.returned_us = returned;
        self.evidence.ordinal = self.counts.presented;
        Ok(self.evidence)
    }
}

const MAX_RETRIES: usize = 8;

fn retry_allowed(retries: usize, elapsed: Duration) -> Result<()> {
    ensure!(
        retries < MAX_RETRIES && elapsed < Duration::from_secs(5),
        "surface acquisition exhausted"
    );
    Ok(())
}

impl Destination for Swapchain<'_> {
    fn format(&self) -> w::TextureFormat {
        self.config.format
    }

    fn acquire(&mut self, gpu: &Gpu) -> Result<Attachments<'_>> {
        let begin = self.start.elapsed().as_micros();
        let timer = Instant::now();
        let mut retries = Vec::new();
        let size = [self.config.width, self.config.height];
        loop {
            gpu.check()?;
            let actual = self.window.size()?;
            let reason = if actual.contains(&0) {
                self.reconfigure = true;
                "suspended"
            } else {
                ensure!(
                    actual == size,
                    "unexpected client size {actual:?}, expected {size:?}"
                );
                if self.reconfigure {
                    self.configure(gpu, "refresh")?;
                }
                let call = self.start.elapsed().as_micros();
                let result = self.surface.get_current_texture();
                let acquired = self.start.elapsed().as_micros();
                self.reconfigure = matches!(
                    result,
                    Current::Suboptimal(_) | Current::Outdated | Current::Lost
                );
                match result {
                    Current::Success(texture) | Current::Suboptimal(texture) => {
                        self.counts.acquire()?;
                        ensure!(
                            [texture.texture.width(), texture.texture.height()] == size
                                && texture.texture.format() == self.config.format
                        );
                        let color = texture.texture.create_view(&Default::default());
                        let evidence = Presentation {
                            begin_us: begin,
                            acquire_us: call,
                            acquired_us: acquired,
                            size,
                            generation: self.configurations.len(),
                            suboptimal: self.reconfigure,
                            retries,
                            present_us: 0,
                            returned_us: 0,
                            ordinal: 0,
                        };
                        return Ok(Attachments {
                            color,
                            depth: &self.depth,
                            offscreen: None,
                            surface: Some(Acquired {
                                texture,
                                window: self.window,
                                start: self.start,
                                counts: &mut self.counts,
                                evidence,
                            }),
                        });
                    }
                    Current::Timeout => "timeout",
                    Current::Occluded => "occluded",
                    Current::Outdated => "outdated",
                    Current::Lost => {
                        self.surface = self.window.surface(gpu)?;
                        ensure!(gpu.adapter.is_surface_supported(&self.surface));
                        "lost"
                    }
                    Current::Validation => bail!("surface validation failed"),
                }
            };
            retry_allowed(retries.len(), timer.elapsed())
                .with_context(|| format!("last status: {reason}"))?;
            retries.push(reason);
            self.retries += 1;
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn diagnostics(
        &mut self,
        gpu: &Gpu,
        package: &Package,
        renderer: &Renderer,
        scene: &Scene<'_>,
        output: &Path,
    ) -> Result<Option<Value>> {
        if !self.config.usage.contains(T::COPY_SRC) {
            return Ok(None);
        }
        let start = self.start;
        let now = move || start.elapsed().as_micros() as u64;
        let m = package.manifest();
        let f = m.frames.last().context("missing last pose")?;
        let b = f.batches.last().context("missing last selection")?;
        let (audit, selected) = scene.audit(f, b, true)?;
        let wait_us = now();
        gpu.drain()?;
        let drained_us = now();
        let mut reports = Vec::new();
        let mut baseline = None;
        for (index, size) in [m.viewport, [960, 640], m.viewport].into_iter().enumerate() {
            let begin_us = now();
            if index > 0 {
                self.window.resize(size)?;
                [self.config.width, self.config.height] = size;
                self.configure(gpu, "WM_SIZE")?;
            }
            let events = self.window.size_events();
            let bgra = self.config.format == w::TextureFormat::Bgra8UnormSrgb;
            let frame = self.acquire(gpu)?;
            let surface = frame.surface.context("missing surface")?;
            renderer.set_camera(gpu, f, m.clip, size);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            let draws = renderer.draw(&mut encoder, &frame.color, frame.depth, None, &selected);
            ensure!(
                draws.primitives > 0
                    && draws.primitives == audit.visible_triangles
                    && draws.objects == audit.visible_objects
                    && draws
                        .ids
                        .iter()
                        .copied()
                        .eq(selected.iter().filter(|m| m.instances > 0).map(|m| m.id))
            );
            let buffer = offscreen::copy_planes(gpu, &mut encoder, &surface.texture.texture, None)?;
            let commands = encoder.finish();
            let submit_us = now();
            let submission = gpu
                .queue
                .submit([commands])
                .context("diagnostic submission")?;
            let submitted_us = now();
            let (tx, rx) = mpsc::channel();
            gpu.queue.on_submitted_work_done(move || {
                let _ = tx.send(now());
            });
            let presentation = surface.present(gpu, submission)?;
            let map_us = now();
            let mut pixels = offscreen::read(gpu, buffer)?;
            let mapped_us = now();
            let done = rx.try_recv()?;
            ensure!((submitted_us..=mapped_us).contains(&done));
            if bgra {
                for p in pixels.as_chunks_mut::<4>().0 {
                    p.swap(0, 2);
                }
            }
            let view = View::at_size(m, f, size);
            let mut fragments = vec![0; m.resources.len() * 4 + 1];
            let reference = view.raster(package, b, &mut fragments)?;
            let counts = inspect(&pixels, &reference)?;
            if index == 0 {
                baseline = Some(pixels.clone());
            }
            if index == 2 {
                ensure!(
                    baseline.as_ref() == Some(&pixels),
                    "restored content changed"
                );
            }
            let png = format!("window-{index}-{}x{}.png", size[0], size[1]);
            let write_us = now();
            offscreen::save(&output.join(&png), size, &pixels)?;
            reports.push(json!({"begin_us":begin_us,"size":size,"size_events":events,"presentation":presentation,
                "png":png,"counts":counts,"draw_calls":draws.calls,"primitives":draws.primitives,"submitted":draws.ids,
                "submit_us":submit_us,"post_draw_us":submitted_us,"gpu_done_us":done,"map_us":map_us,
                "mapped_us":mapped_us,"write_us":write_us,"end_us":now()}));
        }
        Ok(Some(
            json!({"wait_us":wait_us,"drained_us":drained_us,"frames":reports,"tick":f.tick,
            "batch":f.batches.len()-1,"name":f.name,"session":f.session,"eye":f.eye,"yaw":f.yaw,"pitch":f.pitch,
            "restored_equal":true}),
        ))
    }
}

// The independent pinhole raster checks the silhouette at the actual aspect ratio.
fn inspect(rgba: &[u8], reference: &[crate::reference::Pixel]) -> Result<Value> {
    ensure!(rgba.len() == reference.len() * 4);
    let mut foreground = 0;
    let mut background = 0;
    for (pixel, cpu) in rgba.as_chunks::<4>().0.iter().zip(reference) {
        ensure!(pixel[3] == 255, "nonopaque surface");
        if !cpu.interior() {
            continue;
        }
        let clear = pixel[..3] == [151, 185, 208];
        ensure!(
            clear == (cpu.front.tag == 0),
            "CPU/surface silhouette mismatch"
        );
        if clear {
            background += 1;
        } else {
            foreground += 1;
        }
    }
    ensure!(foreground > 0 && background > 0, "uniform surface");
    Ok(
        json!({"interior_foreground":foreground,"interior_background":background,"uncertain":reference.len()-foreground-background}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use PresentMode::*;
    #[test]
    fn acquire_cannot_skip_unfinished_frame() {
        let mut counts = Counts::default();
        counts.acquire().unwrap();
        assert!(counts.complete(1).is_err());
        assert!(counts.acquire().is_err());
        counts.submitted += 1;
        assert!(counts.acquire().is_err());
        counts.presented += 1;
        counts.complete(1).unwrap();
        assert!(counts.complete(2).is_err());
        counts.acquire().unwrap();
        assert!(counts.complete(1).is_err());
    }
    #[test]
    fn prefer_uncapped_and_expose_fallback() {
        assert_eq!(choose_mode(&[Fifo, Mailbox, Immediate]).unwrap(), Immediate);
        assert_eq!(choose_mode(&[Fifo, Mailbox]).unwrap(), Mailbox);
        assert_eq!(choose_mode(&[Fifo]).unwrap(), Fifo);
        assert!(choose_mode(&[]).is_err());
    }
    #[test]
    fn retries_bounded_by_count_and_time() {
        assert!(retry_allowed(MAX_RETRIES - 1, Duration::ZERO).is_ok());
        assert!(retry_allowed(MAX_RETRIES, Duration::ZERO).is_err());
        assert!(retry_allowed(0, Duration::from_secs(5)).is_err());
    }
    #[test]
    fn reject_uniform_and_nonopaque() {
        let cpu = [crate::reference::Pixel::default()];
        assert!(inspect(&[151, 185, 208, 255], &cpu).is_err());
        assert!(inspect(&[151, 185, 208, 0], &cpu).is_err());
        assert!(inspect(&[0, 0, 0, 255], &cpu).is_err());
    }
}
