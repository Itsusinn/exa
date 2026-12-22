//! Keep world lighting linear through transparency and multisample resolve.
//! The post-processing and UI passes consume the resulting display-referred color.
use super::w;
use anyhow::{ensure, Result};
use std::sync::Mutex;

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::reference;

pub(super) const HDR: w::TextureFormat = w::TextureFormat::Rgba16Float;

pub(super) struct Tone {
    pipeline: w::RenderPipeline,
    cached: Mutex<Option<Target>>,
}

#[derive(Clone)]
pub(super) struct Target {
    pub view: w::TextureView,
    group: w::BindGroup,
    size: [u32; 2],
}

impl Tone {
    pub fn new(device: &w::Device, format: w::TextureFormat) -> Self {
        let shader = device.create_shader_module(w::include_wgsl!("tone.wgsl"));
        let pipeline = device.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("fixed exposure"),
            layout: None,
            vertex: w::VertexState {
                module: &shader,
                entry_point: Some("triangle"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(w::FragmentState {
                module: &shader,
                entry_point: Some(if format.has_srgb_suffix() {
                    "hardware_srgb"
                } else {
                    "manual_srgb"
                }),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            cached: Mutex::default(),
        }
    }

    pub fn clear(&mut self) {
        self.cached = Mutex::default();
    }

    // Only allocation and handle cloning use the lock. Encoding never holds it.
    pub fn target(&self, device: &w::Device, output: &w::TextureView) -> Result<Target> {
        let t = output.texture();
        let size = [t.width(), t.height()];
        ensure!(
            t.sample_count() == 1,
            "Expected single-sample display target"
        );
        let mut slot = self
            .cached
            .lock()
            .map_err(|_| anyhow::anyhow!("Scene target lock poisoned"))?;
        if let Some(current) = slot.as_ref().filter(|v| v.size == size) {
            return Ok(current.clone());
        }
        let usage = w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING;
        #[cfg(test)]
        let usage = usage | w::TextureUsages::COPY_SRC;
        let view = device
            .create_texture(&w::TextureDescriptor {
                label: Some("world radiance"),
                size: w::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format: HDR,
                usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
            .create_view(&Default::default());
        let group = device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("radiance input"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[w::BindGroupEntry {
                binding: 0,
                resource: w::BindingResource::TextureView(&view),
            }],
        });
        let target = Target { view, group, size };
        *slot = Some(target.clone());
        Ok(target)
    }

    pub fn resolve(
        &self,
        encoder: &mut w::CommandEncoder,
        source: &Target,
        output: &w::TextureView,
    ) {
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("world color mapping"),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: output,
                resolve_target: None,
                depth_slice: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::BLACK),
                    store: w::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &source.group, &[]);
        pass.draw(0..3, 0..1);
    }
}
