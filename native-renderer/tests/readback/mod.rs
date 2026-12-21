use anyhow::{ensure, Result};
use exa_native_client::controller::Camera;
use exa_native_renderer::gpu::{Faults, Renderer, DEPTH};
use std::{fs, path::Path, sync::mpsc, time::Duration};
use wgpu as w;

pub const COLOR: w::TextureFormat = w::TextureFormat::Rgba8UnormSrgb;

pub struct CaptureGpu<'a> {
    pub device: &'a w::Device,
    pub queue: &'a w::Queue,
    pub faults: &'a Faults,
    pub out: &'a Path,
}

#[derive(Debug)]
pub struct Image {
    pub center_rgb: [u8; 3],
    pub covered: usize,
    center_depth: f32,
    pixels: usize,
}

impl Image {
    pub fn verify(&self, expected: f32) -> Result<()> {
        ensure!(self.covered > self.pixels / 10 && self.covered < self.pixels);
        ensure!((self.center_depth - expected).abs() < 1e-6, "{self:?}");
        ensure!(self.center_rgb != [0; 3]);
        Ok(())
    }
}

impl CaptureGpu<'_> {
    pub fn capture(
        &self,
        renderer: &Renderer,
        camera: Camera,
        [width, height]: [u32; 2],
        name: &str,
    ) -> Result<Image> {
        let size = w::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let target = |format| {
            self.device.create_texture(&w::TextureDescriptor {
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
        let color = target(COLOR);
        let depth = target(DEPTH);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let draws = renderer.encode(
            &mut encoder,
            &color.create_view(&Default::default()),
            &depth.create_view(&Default::default()),
            camera,
            [width, height],
        )?;
        let stride = (width * 4).next_multiple_of(w::COPY_BYTES_PER_ROW_ALIGNMENT);
        let bytes = u64::from(stride) * u64::from(height);
        let buffer = self.device.create_buffer(&w::BufferDescriptor {
            label: Some("offscreen readback"),
            size: bytes * 2,
            usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        for (texture, offset) in [(&color, 0), (&depth, bytes)] {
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
        }
        let submission = self.queue.submit([encoder.finish()]);
        self.faults.check()?;
        ensure!(submission.is_some(), "GPU rejected submission");
        let (tx, rx) = mpsc::channel();
        buffer.slice(..).map_async(w::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let status = self.device.poll(w::PollType::Wait {
            submission_index: submission,
            timeout: Some(Duration::from_secs(30)),
        });
        self.faults.check()?;
        status?;
        rx.try_recv()??;
        let mapped = buffer.slice(..).get_mapped_range()?;
        let mut raw = Vec::new();
        for row in mapped.chunks_exact(stride as usize) {
            raw.extend_from_slice(&row[..width as usize * 4]);
        }
        drop(mapped);
        buffer.unmap();

        let pixels = (width * height) as usize;
        let (rgba, z) = raw.split_at(pixels * 4);
        fs::write(self.out.join(format!("{name}.depth-f32le")), z)?;
        let file = fs::File::create_new(self.out.join(format!("{name}.png")))?;
        let mut png = png::Encoder::new(file, width, height);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = png.write_header()?;
        writer.write_image_data(rgba)?;
        writer.finish()?;
        let center = pixels / 2 * 4;
        let mut covered = 0;
        let (depths, tail) = z.as_chunks::<4>();
        ensure!(tail.is_empty() && depths.len() == pixels);
        for &d in depths {
            let depth = f32::from_le_bytes(d);
            ensure!((0.0..=1.0).contains(&depth));
            covered += usize::from(depth > 0.);
        }
        let image = Image {
            center_rgb: rgba[center..center + 3].try_into()?,
            covered,
            center_depth: f32::from_le_bytes(depths[pixels / 2]),
            pixels,
        };
        eprintln!("{name} {width}x{height} {camera:?} {draws:?} {image:?}");
        Ok(image)
    }
}
