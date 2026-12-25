use super::{Painter, DEPTH, HEIGHT, WIDTH};
use crate::world_text::Mesh;
use anyhow::{ensure, Context as _, Result};
use egui::{Context, FullOutput};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    time::{Duration, SystemTime},
};
use wgpu as w;

pub(super) struct Probe {
    painter: Painter,
    pub out: PathBuf,
    errors: mpsc::Receiver<String>,
}

impl Probe {
    pub async fn open() -> Result<Self> {
        const NAME: &str = "AMD Radeon RX 7900 XTX";
        ensure!(std::env::var("EXA_R10_ADAPTER").as_deref() == Ok(NAME));
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
        let out = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("target")
            .join(format!("m8g7b-{}", stamp.as_nanos()));
        fs::create_dir(&out)?;
        eprintln!("evidence directory {}", out.display());
        let instance = w::Instance::new(w::InstanceDescriptor {
            backends: w::Backends::VULKAN,
            ..w::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance
            .enumerate_adapters(w::Backends::VULKAN)
            .await
            .into_iter()
            .find(|adapter| {
                let i = adapter.get_info();
                i.backend == w::Backend::Vulkan
                    && i.device_type == w::DeviceType::DiscreteGpu
                    && i.vendor == 0x1002
                    && i.name == NAME
            })
            .context("requested Vulkan discrete GPU unavailable, GPU unverified")?;
        eprintln!("{:?}", adapter.get_info());
        let (device, queue) = adapter.request_device(&Default::default()).await?;
        let (tx, errors) = mpsc::channel();
        let lost = tx.clone();
        device.set_device_lost_callback(move |reason, message| {
            if reason == w::DeviceLostReason::Unknown {
                let _ = lost.send(format!("device lost: {message}"));
            }
        });
        device.on_uncaptured_error(Arc::new(move |error: w::Error| {
            let _ = tx.send(error.to_string());
        }));
        let probe = Self {
            painter: Painter::new(&device, &queue),
            out,
            errors,
        };
        probe.check()?;
        Ok(probe)
    }

    fn check(&self) -> Result<()> {
        if let Ok(error) = self.errors.try_recv() {
            anyhow::bail!("{error}");
        }
        Ok(())
    }

    pub fn capture(
        &mut self,
        ctx: &Context,
        frame: &mut FullOutput,
        mesh: &Mesh,
        name: &str,
        format: w::TextureFormat,
        wall: f32,
    ) -> Result<Vec<u8>> {
        self.check()?;
        let device = self.painter.device.clone();
        let size = w::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        };
        let texture = |format| {
            device.create_texture(&w::TextureDescriptor {
                label: Some(name),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format,
                usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let color = texture(format);
        let depth = texture(DEPTH);
        let view = color.create_view(&Default::default());
        let z = depth.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&w::RenderPassDescriptor {
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::BLUE),
                    store: w::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                view: &z,
                depth_ops: Some(w::Operations {
                    load: w::LoadOp::Clear(wall),
                    store: w::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        }));
        let glyphs = self
            .painter
            .paint_with_world(ctx, frame, &mut encoder, &view, &z, mesh)?;
        self.check()?;
        ensure!(glyphs * 6 == mesh.indices().len());
        ensure!(frame.shapes.is_empty() && frame.textures_delta.is_empty());
        let bytes = u64::from(WIDTH * HEIGHT * 4);
        let buffer = device.create_buffer(&w::BufferDescriptor {
            label: Some(name),
            size: bytes * 2,
            usage: w::BufferUsages::MAP_READ | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        for (target, offset) in [(&color, 0), (&depth, bytes)] {
            encoder.copy_texture_to_buffer(
                target.as_image_copy(),
                w::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: w::TexelCopyBufferLayout {
                        offset,
                        bytes_per_row: Some(WIDTH * 4),
                        rows_per_image: None,
                    },
                },
                size,
            );
        }
        let submission = self.painter.queue.submit([encoder.finish()]);
        self.check()?;
        ensure!(submission.is_some(), "GPU rejected submission");
        let (tx, rx) = mpsc::channel();
        buffer.slice(..).map_async(w::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let status = device.poll(w::PollType::Wait {
            submission_index: submission,
            timeout: Some(Duration::from_secs(30)),
        });
        self.check()?;
        status?;
        rx.try_recv()??;
        let mapped = buffer.slice(..).get_mapped_range()?;
        let (pixels, depths) = mapped.split_at(bytes as usize);
        let mut rgba = pixels.to_vec();
        fs::write(self.out.join(format!("{name}.depth32")), depths)?;
        ensure!(depths
            .as_chunks::<4>()
            .0
            .iter()
            .all(|z| *z == wall.to_le_bytes()));
        drop(mapped);
        buffer.unmap();
        if format == w::TextureFormat::Bgra8UnormSrgb {
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
        }
        let file = File::create_new(self.out.join(format!("{name}.png")))?;
        let mut png = png::Encoder::new(file, WIDTH, HEIGHT);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = png.write_header()?;
        writer.write_image_data(&rgba)?;
        writer.finish()?;
        let changed = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| **p != [0, 0, 255, 255])
            .count();
        let scale = frame.pixels_per_point;
        let report = format!("{format:?} {WIDTH}×{HEIGHT} scale={scale} glyphs={glyphs} pixels={changed} depth={wall}");
        fs::write(self.out.join(format!("{name}.txt")), report)?;
        self.check()?;
        Ok(rgba)
    }
}
