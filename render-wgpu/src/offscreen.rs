use crate::gpu::{Gpu, COLOR, DEPTH};
use anyhow::{ensure, Result};
use std::{fs::File, path::Path, sync::mpsc};
use wgpu::{self as w, TextureUsages as T};

pub struct Offscreen {
    texture: w::Texture,
    depth_texture: w::Texture,
    tag_texture: Option<w::Texture>,
    pub tag: Option<w::TextureView>,
    pub color: w::TextureView,
    pub depth: w::TextureView,
}

impl Offscreen {
    pub fn new(gpu: &Gpu, [width, height]: [u32; 2], capture: bool, probe: bool) -> Result<Self> {
        let size = w::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let create = |format, usage| {
            gpu.device.create_texture(&w::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let texture = create(
            COLOR,
            if capture || probe {
                T::RENDER_ATTACHMENT | T::COPY_SRC
            } else {
                T::RENDER_ATTACHMENT
            },
        );
        let color = texture.create_view(&Default::default());
        let usage = if probe {
            T::RENDER_ATTACHMENT | T::COPY_SRC
        } else {
            T::RENDER_ATTACHMENT
        };
        let depth_texture = create(DEPTH, usage);
        let depth = depth_texture.create_view(&Default::default());
        let tag_texture = probe.then(|| create(crate::gpu::TAG, usage));
        let tag = tag_texture
            .as_ref()
            .map(|t| t.create_view(&Default::default()));
        gpu.check()?;
        Ok(Self {
            texture,
            depth_texture,
            tag_texture,
            tag,
            color,
            depth,
        })
    }

    pub fn copy(&self, gpu: &Gpu, encoder: &mut w::CommandEncoder) -> Result<w::Buffer> {
        copy_planes(
            gpu,
            encoder,
            &self.texture,
            self.tag_texture
                .as_ref()
                .map(|tag| (&self.depth_texture, tag)),
        )
    }
}

pub fn copy_planes(
    gpu: &Gpu,
    encoder: &mut w::CommandEncoder,
    color: &w::Texture,
    probe: Option<(&w::Texture, &w::Texture)>,
) -> Result<w::Buffer> {
    let size = color.size();
    let stride = size.width * 4;
    ensure!(stride.is_multiple_of(w::COPY_BYTES_PER_ROW_ALIGNMENT));
    let bytes = u64::from(stride) * u64::from(size.height);
    let buffer = gpu.device.create_buffer(&w::BufferDescriptor {
        label: Some("capture"),
        size: if probe.is_some() { bytes * 3 } else { bytes },
        usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut copy = |t: &w::Texture, offset| {
        encoder.copy_texture_to_buffer(
            t.as_image_copy(),
            w::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: w::TexelCopyBufferLayout {
                    offset,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            size,
        )
    };
    copy(color, 0);
    if let Some((depth, tags)) = probe {
        copy(depth, bytes);
        copy(tags, bytes * 2);
    }
    Ok(buffer)
}

pub fn read(gpu: &Gpu, buffer: w::Buffer) -> Result<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    buffer.slice(..).map_async(w::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    gpu.drain()?;
    rx.try_recv()??;
    let pixels = buffer.slice(..).get_mapped_range()?.to_vec();
    buffer.unmap();
    Ok(pixels)
}

pub fn save(path: &Path, [w, h]: [u32; 2], pixels: &[u8]) -> Result<()> {
    let mut encoder = png::Encoder::new(File::create_new(path)?, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels)?;
    writer.finish()?;
    Ok(())
}
