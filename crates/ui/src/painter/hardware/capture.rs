use super::Painter;
use anyhow::{ensure, Context as _, Result};
use egui::{Context, FullOutput};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    time::{Duration, SystemTime},
};
use wgpu as w;

pub(crate) struct Probe {
    pub painter: Painter,
    pub out: PathBuf,
    errors: mpsc::Receiver<String>,
}

impl Probe {
    pub(in crate::painter) async fn open(prefix: &str) -> Result<Self> {
        let name = std::env::var("EXA_R10_ADAPTER")?;
        ensure!(
            name == "AMD Radeon RX 7900 XTX"
                || (cfg!(target_os = "linux") && name == "AMD Radeon RX 7900 XTX (RADV NAVI31)")
        );
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
        let out = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("target")
            .join(format!("{prefix}-{}", stamp.as_nanos()));
        Self::hardware(out, &name, true).await
    }

    pub async fn isolated(child: &str) -> Result<Self> {
        let target = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .canonicalize()?;
        let root =
            PathBuf::from(std::env::var_os("EXA_HOST_TEST_DIR").context("Missing test directory")?)
                .canonicalize()?;
        ensure!(root.starts_with(&target) && root != target);
        Self::hardware(root.join(child), &std::env::var("EXA_R10_ADAPTER")?, false).await
    }

    async fn hardware(out: PathBuf, name: &str, require_radeon: bool) -> Result<Self> {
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
                    && i.name == name
                    && matches!(
                        i.device_type,
                        w::DeviceType::DiscreteGpu | w::DeviceType::IntegratedGpu
                    )
                    && (!require_radeon
                        || (i.device_type == w::DeviceType::DiscreteGpu && i.vendor == 0x1002))
            })
            .context("requested Vulkan hardware unavailable, GPU unverified")?;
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

    pub(in crate::painter) fn check(&self) -> Result<()> {
        if let Ok(error) = self.errors.try_recv() {
            anyhow::bail!("{error}");
        }
        Ok(())
    }

    pub fn capture(
        &mut self,
        ctx: &Context,
        frame: &mut FullOutput,
        name: &str,
        [width, height]: [u32; 2],
        format: w::TextureFormat,
    ) -> Result<Vec<u8>> {
        self.check()?;
        let device = self.painter.device.clone();
        let size = w::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let target = device.create_texture(&w::TextureDescriptor {
            label: Some(name),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format,
            usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = target.create_view(&Default::default());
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
            ..Default::default()
        }));
        let commands = frame.platform_output.commands.len();
        let viewports = frame.viewport_output.len();
        self.painter.paint(ctx, frame, &mut encoder, &view)?;
        self.check()?;
        ensure!(frame.platform_output.commands.len() == commands);
        ensure!(frame.viewport_output.len() == viewports);
        ensure!(frame.shapes.is_empty() && frame.textures_delta.is_empty());
        let rgba = self.readback(encoder, name, &target, None)?;
        eprintln!(
            "{name} {format:?} {width}×{height} scale={} draws={} textures={}",
            frame.pixels_per_point,
            self.painter.geometry.draws.len(),
            self.painter.textures.len()
        );
        self.check()?;
        Ok(rgba)
    }

    pub(in crate::painter) fn readback(
        &self,
        mut encoder: w::CommandEncoder,
        name: &str,
        color: &w::Texture,
        depth: Option<(&w::Texture, f32)>,
    ) -> Result<Vec<u8>> {
        let device = &self.painter.device;
        let size = color.size();
        let (width, height) = (size.width, size.height);
        let stride = (width * 4).next_multiple_of(w::COPY_BYTES_PER_ROW_ALIGNMENT);
        let bytes = u64::from(stride) * u64::from(height);
        let buffer = device.create_buffer(&w::BufferDescriptor {
            label: Some(name),
            size: if depth.is_some() { bytes * 2 } else { bytes },
            usage: w::BufferUsages::MAP_READ | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut copy = |texture: &w::Texture, offset| {
            encoder.copy_texture_to_buffer(
                texture.as_image_copy(),
                w::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: w::TexelCopyBufferLayout {
                        offset,
                        bytes_per_row: Some(stride),
                        rows_per_image: None,
                    },
                },
                size,
            );
        };
        copy(color, 0);
        if let Some((texture, _)) = depth {
            copy(texture, bytes);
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
        // Strip row padding independently from both four-byte planes.
        let unpack = |plane: &[u8]| -> Vec<u8> {
            plane
                .chunks_exact(stride as usize)
                .flat_map(|row| &row[..width as usize * 4])
                .copied()
                .collect()
        };
        let (pixels, depths) = mapped.split_at(bytes as usize);
        let mut rgba = unpack(pixels);
        if let Some((_, wall)) = depth {
            let depths = unpack(depths);
            fs::write(self.out.join(format!("{name}.depth32")), &depths)?;
            ensure!(depths
                .as_chunks::<4>()
                .0
                .iter()
                .all(|z| *z == wall.to_le_bytes()));
        }
        drop(mapped);
        buffer.unmap();
        if color.format() == w::TextureFormat::Bgra8UnormSrgb {
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
        }
        let file = File::create_new(self.out.join(format!("{name}.png")))?;
        let mut png = png::Encoder::new(file, width, height);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = png.write_header()?;
        writer.write_image_data(&rgba)?;
        writer.finish()?;
        self.check()?;
        Ok(rgba)
    }
}
