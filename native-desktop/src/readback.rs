use anyhow::{ensure, Result};
use std::{
    fs::File,
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};
use wgpu as w;

pub struct Readback {
    buffer: w::Buffer,
    stride: u32,
    width: u32,
    height: u32,
    bgra: bool,
}

impl Readback {
    pub fn encode(
        device: &w::Device,
        encoder: &mut w::CommandEncoder,
        source: &w::Texture,
    ) -> Result<Self> {
        let width = source.width();
        let height = source.height();
        let stride = (width * 4).next_multiple_of(w::COPY_BYTES_PER_ROW_ALIGNMENT);
        let size = u64::from(stride) * u64::from(height);
        ensure!(
            size <= device.limits().max_buffer_size,
            "截图超过显存缓冲上限"
        );
        let buffer = device.create_buffer(&w::BufferDescriptor {
            label: Some("窗口截图"),
            size,
            usage: w::BufferUsages::MAP_READ | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            source.as_image_copy(),
            w::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: w::TexelCopyBufferLayout {
                    bytes_per_row: Some(stride),
                    ..Default::default()
                },
            },
            source.size(),
        );
        Ok(Self {
            buffer,
            stride,
            width,
            height,
            bgra: source.format() == w::TextureFormat::Bgra8UnormSrgb,
        })
    }

    pub fn save(
        self,
        device: &w::Device,
        submission: w::SubmissionIndex,
        deadline: Instant,
        path: &Path,
    ) -> Result<()> {
        let (tx, rx) = mpsc::channel();
        self.buffer.slice(..).map_async(w::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let left = deadline.saturating_duration_since(Instant::now());
        ensure!(!left.is_zero(), "截图超时");
        device.poll(w::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(left.min(Duration::from_secs(10))),
        })?;
        rx.try_recv()??;
        let mapped = self.buffer.slice(..).get_mapped_range()?;
        let data = rgba(&mapped, self.stride, self.width, self.bgra);
        drop(mapped);
        self.buffer.unmap();
        let mut png = png::Encoder::new(File::create_new(path)?, self.width, self.height);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = png.write_header()?;
        writer.write_image_data(&data)?;
        writer.finish()?;
        ensure!(Instant::now() < deadline, "截图写入超时");
        Ok(())
    }
}

fn rgba(mapped: &[u8], stride: u32, width: u32, bgra: bool) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(mapped.len());
    for row in mapped.chunks_exact(stride as usize) {
        pixels.extend_from_slice(&row[..width as usize * 4]);
    }
    if bgra {
        for p in pixels.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
    }
    pixels
}

#[test]
fn strips_padding_and_converts_swapchain_order() {
    let rows = [1, 2, 3, 4, 0, 0, 0, 0, 5, 6, 7, 8, 0, 0, 0, 0];
    assert_eq!(rgba(&rows, 8, 1, true), [3, 2, 1, 4, 7, 6, 5, 8]);
    assert_eq!(rgba(&rows, 8, 1, false), [1, 2, 3, 4, 5, 6, 7, 8]);
}
