//! Temporal resolve ahead of UI painting. The caller submits each encoded world exactly once.
use super::{Antialiasing, Renderer, WorldView, DEPTH};
use crate::Projection;
use anyhow::{ensure, Result};
use exa_client_runtime::{terrain::Network, Scope};
use wgpu::{self as w, TextureUsages as Usage};

mod history;
use history::{Frame, Step};
#[cfg(test)]
mod tests;

pub(super) type Publication = Option<(Scope, Option<Network>)>;

struct History {
    color: w::TextureView,
    depth: w::TextureView,
}

pub(super) struct Temporal {
    pipeline: w::RenderPipeline,
    transform: w::Buffer,
    pub source: w::TextureView,
    depth: w::TextureView,
    images: [History; 2],
    inputs: [w::BindGroup; 2],
    previous: Option<(Frame, usize)>,
    read: usize,
}

fn pipeline(device: &w::Device, format: w::TextureFormat) -> w::RenderPipeline {
    let shader = device.create_shader_module(w::include_wgsl!("taa.wgsl"));
    device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some("temporal resolve"),
        layout: None,
        vertex: w::VertexState {
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(w::FragmentState {
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            targets: &[Some(format.into()), Some(format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: Some(w::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(w::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn binding(
    device: &w::Device,
    pipeline: &w::RenderPipeline,
    motion: &w::Buffer,
    source: &w::TextureView,
    depth: &w::TextureView,
    prev: &History,
) -> w::BindGroup {
    device.create_bind_group(&w::BindGroupDescriptor {
        label: Some("current world and previous image"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            w::BindGroupEntry {
                binding: 0,
                resource: motion.as_entire_binding(),
            },
            w::BindGroupEntry {
                binding: 1,
                resource: w::BindingResource::TextureView(source),
            },
            w::BindGroupEntry {
                binding: 2,
                resource: w::BindingResource::TextureView(depth),
            },
            w::BindGroupEntry {
                binding: 3,
                resource: w::BindingResource::TextureView(&prev.color),
            },
            w::BindGroupEntry {
                binding: 4,
                resource: w::BindingResource::TextureView(&prev.depth),
            },
        ],
    })
}

impl Renderer {
    /// Pass the current sampleable world depth. None drops all history and filter attachments.
    pub fn set_taa(&mut self, depth: Option<&w::TextureView>) -> Result<()> {
        self.faults.check()?;
        let Some(depth) = depth else {
            if matches!(self.aa, Antialiasing::Taa(_)) {
                self.aa = Antialiasing::Off;
            }
            return Ok(());
        };
        if matches!(&self.aa, Antialiasing::Taa(a) if &a.depth == depth) {
            return Ok(());
        }
        let tex = depth.texture();
        ensure!(
            tex.format() == DEPTH
                && tex.sample_count() == 1
                && tex
                    .usage()
                    .contains(Usage::RENDER_ATTACHMENT | Usage::TEXTURE_BINDING),
            "TAA needs sampleable single-sample scene depth"
        );
        ensure!(
            matches!(
                self.format,
                w::TextureFormat::Bgra8UnormSrgb | w::TextureFormat::Rgba8UnormSrgb
            ),
            "TAA requires an sRGB color target"
        );
        let device = &self.device;
        let size = tex.size();
        if let Some(t) = self
            .aa
            .taa_mut()
            .filter(|a| a.depth.texture().size() == size)
        {
            t.inputs = t
                .images
                .each_ref()
                .map(|prev| binding(device, &t.pipeline, &t.transform, &t.source, depth, prev));
            t.depth = depth.clone();
            return self.faults.check();
        }
        let (pipeline, transform) = match std::mem::take(&mut self.aa) {
            Antialiasing::Taa(old) => (old.pipeline, old.transform),
            _ => (
                pipeline(device, self.format),
                device.create_buffer(&w::BufferDescriptor {
                    label: Some("camera reprojection"),
                    size: 80,
                    usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
            ),
        };
        self.faults.check()?;
        let target = |format| {
            device
                .create_texture(&w::TextureDescriptor {
                    label: Some("temporal scene"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: w::TextureDimension::D2,
                    format,
                    usage: Usage::RENDER_ATTACHMENT | Usage::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let source = target(self.format);
        let images = std::array::from_fn(|_| History {
            color: target(self.format),
            depth: target(DEPTH),
        });
        let inputs = images
            .each_ref()
            .map(|prev| binding(device, &pipeline, &transform, &source, depth, prev));
        self.faults.check()?;
        self.aa = Antialiasing::Taa(Box::new(Temporal {
            pipeline,
            transform,
            images,
            source,
            inputs,
            previous: None,
            read: 0,
            depth: depth.clone(),
        }));
        Ok(())
    }
}

impl Temporal {
    pub fn plan(
        &self,
        publication: Publication,
        view: &WorldView<'_>,
        p: &mut Projection,
        depth: &w::TextureView,
    ) -> Result<Step> {
        ensure!(
            depth == &self.depth
                && [depth.texture().width(), depth.texture().height()] == view.size,
            "TAA attachment changed before encoding"
        );
        Ok(Frame {
            publication,
            eye: p.eye,
            clip: p.clip_from_relative,
            fov: view.camera.fov_degrees,
            seconds: view.seconds,
        }
        .step(self.previous, view.size, p))
    }

    pub fn resolve(
        &mut self,
        queue: &w::Queue,
        encoder: &mut w::CommandEncoder,
        output: &w::TextureView,
        step: Step,
    ) -> bool {
        let mut data = [0f32; 20];
        data[..16].copy_from_slice(&step.transform.to_cols_array());
        let n = step.count.min(7) as f32;
        data[16] = n / (n + 1.);
        queue.write_buffer(&self.transform, 0, bytemuck::cast_slice(&data));
        let next = &self.images[1 - self.read];
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("resolve temporal color and keep unfiltered depth"),
            color_attachments: &[output, &next.color].map(|view| {
                Some(w::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(w::Color::BLACK),
                        store: w::StoreOp::Store,
                    },
                })
            }),
            depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                view: &next.depth,
                depth_ops: Some(w::Operations {
                    load: w::LoadOp::Clear(0.),
                    store: w::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.inputs[self.read], &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        self.previous = Some((step.current, step.count));
        self.read = 1 - self.read;
        step.count > 0
    }
}
