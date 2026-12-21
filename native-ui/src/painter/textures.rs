use std::collections::HashMap;

use anyhow::{ensure, Context, Result};
use egui::{ImageData, TextureFilter, TextureId, TextureOptions, TextureWrapMode, TexturesDelta};
use wgpu as w;

pub(super) type Textures = HashMap<TextureId, Texture>;

pub(super) struct Texture {
    image: w::Texture,
    options: TextureOptions,
    pub group: w::BindGroup,
}

impl Texture {
    pub fn size(&self) -> [usize; 2] {
        [self.image.width() as usize, self.image.height() as usize]
    }
}

// 同一帧可以先重建图集，再对新尺寸连续打补丁。预检期间不写队列。
pub(super) fn validate(
    delta: &TexturesDelta,
    limit: usize,
    current: impl Fn(TextureId) -> Option<[usize; 2]>,
) -> Result<()> {
    for (&id, changes) in &delta.set {
        let mut size = current(id);
        ensure!(!changes.is_empty(), "纹理 {id:?} 更新为空");
        for change in changes {
            let ImageData::Color(image) = &change.image;
            let [width, height] = image.size;
            ensure!(
                width > 0
                    && height > 0
                    && width <= limit
                    && height <= limit
                    && width.checked_mul(height) == Some(image.pixels.len()),
                "纹理 {id:?} 尺寸或数据长度无效"
            );
            ensure!(
                change.options.mipmap_mode.is_none(),
                "纹理 {id:?} 不支持多级渐远过滤"
            );
            if let Some([x, y]) = change.pos {
                let [w, h] = size.with_context(|| format!("缺少局部更新所需的纹理 {id:?}"))?;
                ensure!(
                    x <= w && width <= w - x && y <= h && height <= h - y,
                    "纹理 {id:?} 局部更新越界"
                );
            } else {
                size = Some(image.size);
            }
        }
    }
    Ok(())
}

pub(super) fn upload(
    device: &w::Device,
    queue: &w::Queue,
    layout: &w::BindGroupLayout,
    textures: &mut Textures,
    delta: &TexturesDelta,
) {
    for (&id, changes) in &delta.set {
        for change in changes {
            let ImageData::Color(image) = &change.image;
            let [width, height] = image.size.map(|n| n as u32);
            let size = w::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };
            let options = change.options;
            if change.pos.is_none() && textures.get(&id).map(Texture::size) != Some(image.size) {
                let image = device.create_texture(&w::TextureDescriptor {
                    label: Some("egui"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: w::TextureDimension::D2,
                    format: w::TextureFormat::Rgba8Unorm,
                    usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                });
                let group = bind(device, layout, &image, options);
                textures.insert(
                    id,
                    Texture {
                        image,
                        options,
                        group,
                    },
                );
            }
            let texture = textures.get_mut(&id).expect("已校验纹理更新顺序");
            if texture.options != options {
                texture.group = bind(device, layout, &texture.image, options);
                texture.options = options;
            }
            let [x, y] = change.pos.unwrap_or_default().map(|n| n as u32);
            let mut dst = texture.image.as_image_copy();
            dst.origin = w::Origin3d { x, y, z: 0 };
            queue.write_texture(
                dst,
                image.as_raw(),
                w::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: None,
                },
                size,
            );
        }
    }
}

fn bind(
    device: &w::Device,
    layout: &w::BindGroupLayout,
    image: &w::Texture,
    options: TextureOptions,
) -> w::BindGroup {
    let address = match options.wrap_mode {
        TextureWrapMode::ClampToEdge => w::AddressMode::ClampToEdge,
        TextureWrapMode::Repeat => w::AddressMode::Repeat,
        TextureWrapMode::MirroredRepeat => w::AddressMode::MirrorRepeat,
    };
    let filter = |f| match f {
        TextureFilter::Nearest => w::FilterMode::Nearest,
        TextureFilter::Linear => w::FilterMode::Linear,
    };
    let sampler = device.create_sampler(&w::SamplerDescriptor {
        address_mode_u: address,
        address_mode_v: address,
        mag_filter: filter(options.magnification),
        min_filter: filter(options.minification),
        ..Default::default()
    });
    let view = image.create_view(&Default::default());
    device.create_bind_group(&w::BindGroupDescriptor {
        label: Some("egui"),
        layout,
        entries: &[
            w::BindGroupEntry {
                binding: 0,
                resource: w::BindingResource::TextureView(&view),
            },
            w::BindGroupEntry {
                binding: 1,
                resource: w::BindingResource::Sampler(&sampler),
            },
        ],
    })
}
