//! Photo materials replace only the opaque pass. Retain CPU textures for reuse and release GPU resources with Renderer.
use super::{pipeline::Pipelines, Renderer};
use crate::materials::Maps;
use anyhow::{ensure, Result};
use wgpu as w;

#[cfg(test)]
mod tests;

const SIDE: u32 = 1024;
const GRAIN: u32 = 512;

/// Disable for same-view comparison with the original procedural materials.
#[derive(Clone, Copy, Debug)]
pub struct MaterialOptions {
    pub enabled: bool,
    pub normals: bool,
    pub organic_detiling: bool,
    pub microdetail: bool,
    pub weathering: bool,
    pub contact_ao: bool,
    pub bevel: bool,
    pub variation: bool,
    pub v4: bool,
    pub vegetation: bool,
}

impl Default for MaterialOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            normals: true,
            organic_detiling: true,
            microdetail: true,
            weathering: true,
            contact_ao: true,
            bevel: true,
            variation: true,
            v4: true,
            vegetation: true,
        }
    }
}

impl MaterialOptions {
    // Match surface.wgsl switch order and write together with the camera.
    pub(super) fn bits(self) -> u32 {
        [
            self.normals,
            self.organic_detiling,
            self.microdetail,
            self.weathering,
            self.contact_ao,
            self.bevel,
            self.variation,
            self.v4,
            self.vegetation,
        ]
        .into_iter()
        .enumerate()
        .fold(0, |mask, (i, on)| mask | (u32::from(on) << i))
    }
}

#[derive(Default)]
pub(super) struct State {
    group: Option<w::BindGroup>,
    pub options: MaterialOptions,
}

impl State {
    pub fn bind(&self, pass: &mut w::RenderPass<'_>, pipes: &Pipelines) -> bool {
        if let Some(group) = self.group.as_ref().filter(|_| self.options.enabled) {
            pass.set_pipeline(&pipes.photo);
            pass.set_bind_group(1, group, &[]);
            true
        } else {
            pass.set_pipeline(&pipes.solid);
            false
        }
    }
}

impl Renderer {
    /// Validate every layer before installation. Duplicate calls return false without queueing. Sample on the next submission.
    pub fn install_materials(&mut self, maps: &Maps) -> Result<bool> {
        self.faults.check()?;
        if self.materials_ready() {
            return Ok(false);
        }
        validate(maps)?;
        let group = upload(self, maps)?;
        self.faults.check()?;
        self.material.group = Some(group);
        Ok(true)
    }

    /// Indicates bindable resources on this device. Check device errors via Faults.
    pub fn materials_ready(&self) -> bool {
        self.material.group.is_some()
    }

    pub fn set_material_options(&mut self, options: MaterialOptions) {
        self.material.options = options;
    }
}

fn validate(maps: &Maps) -> Result<()> {
    fn chain(side: u32, levels: &[Vec<u8>]) -> bool {
        levels.len() == side.ilog2() as usize + 1
            && levels.iter().enumerate().all(|(i, bytes)| {
                let width = (side >> i) as usize;
                bytes.len() == width * width * 4
            })
    }
    for (i, (color, surface)) in maps.color.iter().zip(&maps.surface).enumerate() {
        ensure!(
            chain(SIDE, color),
            "invalid dimensions for surface colour layer {i}"
        );
        ensure!(
            chain(SIDE, surface),
            "invalid dimensions for surface normal layer {i}"
        );
    }
    ensure!(
        chain(GRAIN, &maps.granular),
        "invalid grain normal dimensions"
    );
    Ok(())
}

pub(super) fn layout(device: &w::Device) -> w::BindGroupLayout {
    let entry = |binding, ty| w::BindGroupLayoutEntry {
        binding,
        visibility: w::ShaderStages::FRAGMENT,
        ty,
        count: None,
    };
    let texture = |dim| w::BindingType::Texture {
        sample_type: w::TextureSampleType::Float { filterable: true },
        view_dimension: dim,
        multisampled: false,
    };
    device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
        label: Some("photo surfaces"),
        entries: &[
            entry(0, texture(w::TextureViewDimension::D2Array)),
            entry(1, texture(w::TextureViewDimension::D2Array)),
            entry(2, texture(w::TextureViewDimension::D2)),
            entry(3, w::BindingType::Sampler(w::SamplerBindingType::Filtering)),
        ],
    })
}

fn upload(r: &Renderer, maps: &Maps) -> Result<w::BindGroup> {
    let array = |layers: &[Vec<Vec<u8>>], side: u32, format| -> Result<w::TextureView> {
        let texture = r.device.create_texture(&w::TextureDescriptor {
            label: Some("surface mip chain"),
            size: w::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: layers.len() as u32,
            },
            dimension: w::TextureDimension::D2,
            sample_count: 1,
            mip_level_count: side.ilog2() + 1,
            format,
            usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        r.faults.check()?;
        for (layer, levels) in layers.iter().enumerate() {
            for (level, bytes) in levels.iter().enumerate() {
                let width = side >> level;
                let mut dest = texture.as_image_copy();
                dest.origin.z = layer as u32;
                dest.mip_level = level as u32;
                r.queue.write_texture(
                    dest,
                    bytes,
                    w::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
                        rows_per_image: None,
                    },
                    w::Extent3d {
                        width,
                        height: width,
                        depth_or_array_layers: 1,
                    },
                );
                r.faults.check()?;
            }
        }
        Ok(texture.create_view(&Default::default()))
    };
    let color = array(&maps.color, SIDE, w::TextureFormat::Rgba8UnormSrgb)?;
    let surface = array(&maps.surface, SIDE, w::TextureFormat::Rgba8Unorm)?;
    let grain = array(
        std::slice::from_ref(&maps.granular),
        GRAIN,
        w::TextureFormat::Rgba8Unorm,
    )?;
    let sampler = r.device.create_sampler(&w::SamplerDescriptor {
        label: Some("repeating surface sampler"),
        address_mode_u: w::AddressMode::Repeat,
        address_mode_v: w::AddressMode::Repeat,
        min_filter: w::FilterMode::Linear,
        mag_filter: w::FilterMode::Linear,
        mipmap_filter: w::MipmapFilterMode::Linear,
        anisotropy_clamp: 8,
        ..Default::default()
    });
    let view = |binding, texture| w::BindGroupEntry {
        binding,
        resource: w::BindingResource::TextureView(texture),
    };
    Ok(r.device.create_bind_group(&w::BindGroupDescriptor {
        label: Some("photo surfaces"),
        layout: &r.pipelines.photo.get_bind_group_layout(1),
        entries: &[
            view(0, &color),
            view(1, &surface),
            view(2, &grain),
            w::BindGroupEntry {
                binding: 3,
                resource: w::BindingResource::Sampler(&sampler),
            },
        ],
    }))
}
