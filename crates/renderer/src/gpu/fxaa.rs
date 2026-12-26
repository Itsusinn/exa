//! Resolve the world color before depth-tested labels and the interface.
use super::{Antialiasing, Renderer};
use anyhow::{ensure, Result};
use wgpu as w;

#[cfg(test)]
mod tests;

pub(super) struct Fxaa {
    pipeline: w::RenderPipeline,
    inputs: w::BindGroup,
    pub source: w::TextureView,
    pub size: [u32; 2],
}

fn pipeline(device: &w::Device, format: w::TextureFormat) -> w::RenderPipeline {
    let shader = device.create_shader_module(w::include_wgsl!("fxaa.wgsl"));
    device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some("world FXAA"),
        layout: None,
        vertex: w::VertexState {
            module: &shader,
            entry_point: Some("screen"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(w::FragmentState {
            module: &shader,
            entry_point: Some("filter_scene"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

impl Renderer {
    /// Enable FXAA for encode_world at the requested extent. Disable to release its scene target.
    pub fn set_fxaa(&mut self, size: Option<[u32; 2]>) -> Result<()> {
        self.faults.check()?;
        if self.aa.fxaa().map(|aa| aa.size) == size {
            return Ok(());
        }
        let Some([width, height]) = size else {
            self.aa = Antialiasing::Off;
            return Ok(());
        };
        let limit = self.device.limits().max_texture_dimension_2d;
        ensure!(
            (1..=limit).contains(&width) && (1..=limit).contains(&height),
            "Invalid FXAA extent"
        );
        ensure!(
            matches!(
                self.format,
                w::TextureFormat::Rgba8UnormSrgb | w::TextureFormat::Bgra8UnormSrgb
            ),
            "FXAA requires an sRGB color target"
        );
        let device = &self.device;
        let pipeline = match std::mem::take(&mut self.aa) {
            Antialiasing::Fxaa(old) => old.pipeline,
            _ => pipeline(device, self.format),
        };
        self.faults.check()?;
        let source = device
            .create_texture(&w::TextureDescriptor {
                label: Some("unfiltered scene"),
                size: w::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format: self.format,
                usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
            .create_view(&Default::default());
        let sampler = device.create_sampler(&w::SamplerDescriptor {
            label: Some("clamped edge search"),
            min_filter: w::FilterMode::Linear,
            mag_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        let inputs = device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("FXAA source"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                w::BindGroupEntry {
                    binding: 0,
                    resource: w::BindingResource::TextureView(&source),
                },
                w::BindGroupEntry {
                    binding: 1,
                    resource: w::BindingResource::Sampler(&sampler),
                },
            ],
        });
        self.faults.check()?;
        self.aa = Antialiasing::Fxaa(Fxaa {
            source,
            inputs,
            pipeline,
            size: [width, height],
        });
        Ok(())
    }
}

impl Fxaa {
    pub fn resolve(&self, encoder: &mut w::CommandEncoder, output: &w::TextureView) {
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("antialias scene edges"),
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
        pass.set_bind_group(0, &self.inputs, &[]);
        pass.draw(0..3, 0..1);
    }
}
