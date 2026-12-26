//! Single-viewport egui overlay. The host handles windows, platform events, scenes and submission.

mod geometry;
mod textures;
mod world;

#[cfg(test)]
mod hardware;
#[cfg(test)]
pub(crate) use hardware::Probe;
#[cfg(test)]
mod tests;

use anyhow::{bail, ensure, Result};
use egui::{Context, FullOutput};
use wgpu as w;

use geometry::Geometry;
use textures::Textures;

/// Use one egui context and device-queue pair. Retain glyph and mesh buffers across frames.
pub struct Painter {
    device: w::Device,
    queue: w::Queue,
    layout: w::BindGroupLayout,
    rgba: w::RenderPipeline,
    bgra: w::RenderPipeline,
    textures: Textures,
    geometry: Geometry,
    world: world::World,
    vertices: Option<w::Buffer>,
    indices: Option<w::Buffer>,
}

impl Painter {
    pub fn new(device: &w::Device, queue: &w::Queue) -> Self {
        let layout = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("egui"),
            entries: &[
                w::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Texture {
                        sample_type: w::TextureSampleType::Float { filterable: true },
                        view_dimension: w::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                w::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Sampler(w::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let shader = device.create_shader_module(w::include_wgsl!("painter/overlay.wgsl"));
        Self {
            device: device.clone(),
            queue: queue.clone(),
            layout,
            rgba: pipeline(
                device,
                &pipeline_layout,
                &shader,
                w::TextureFormat::Rgba8UnormSrgb,
            ),
            bgra: pipeline(
                device,
                &pipeline_layout,
                &shader,
                w::TextureFormat::Bgra8UnormSrgb,
            ),
            textures: Textures::default(),
            geometry: Geometry::default(),
            world: world::World::default(),
            vertices: None,
            indices: None,
        }
    }

    /// Overlay the final layout pass on the default single-sample sRGB scene view.
    /// Consume shapes and textures_delta while leaving platform and viewport output for the host.
    /// On validation failure discard frame updates. Report the error and rebuild context and painter together.
    /// Queue writes execute on the next submission. Submit this frame before encoding the next.
    pub fn paint(
        &mut self,
        context: &Context,
        output: &mut FullOutput,
        encoder: &mut w::CommandEncoder,
        view: &w::TextureView,
    ) -> Result<()> {
        self.encode(context, output, encoder, view, None)
            .map(|_| ())
    }

    /// Draw readings against reversed depth before the HUD. Pass a default single-sample Depth32Float view.
    /// Count encoded glyph quads independently of submission, presentation and depth test outcomes.
    /// Follow [Self::paint] for context, output, submission and recovery.
    pub fn paint_with_world(
        &mut self,
        context: &Context,
        output: &mut FullOutput,
        encoder: &mut w::CommandEncoder,
        color: &w::TextureView,
        depth: &w::TextureView,
        mesh: &crate::world_text::Mesh,
    ) -> Result<usize> {
        self.encode(context, output, encoder, color, Some((depth, mesh)))
    }

    fn encode(
        &mut self,
        context: &Context,
        output: &mut FullOutput,
        encoder: &mut w::CommandEncoder,
        view: &w::TextureView,
        world: Option<(&w::TextureView, &crate::world_text::Mesh)>,
    ) -> Result<usize> {
        let result = self.encode_frame(context, output, encoder, view, world);
        // egui checks unconsumed deltas in debug builds. Explicitly discard failed frames too.
        output.textures_delta.clear();
        output.shapes.clear();
        result
    }

    fn encode_frame(
        &mut self,
        context: &Context,
        output: &mut FullOutput,
        encoder: &mut w::CommandEncoder,
        view: &w::TextureView,
        world: Option<(&w::TextureView, &crate::world_text::Mesh)>,
    ) -> Result<usize> {
        let target = view.texture();
        ensure!(
            target.sample_count() == 1
                && target.mip_level_count() == 1
                && target.depth_or_array_layers() == 1
                && target.dimension() == w::TextureDimension::D2
                && target.usage().contains(w::TextureUsages::RENDER_ATTACHMENT),
            "UI requires a single-layer single-sample 2D colour target"
        );
        let pipeline = match target.format() {
            w::TextureFormat::Rgba8UnormSrgb => &self.rgba,
            w::TextureFormat::Bgra8UnormSrgb => &self.bgra,
            other => bail!("unsupported UI target format {other:?}"),
        };
        let limits = self.device.limits();
        let delta = &mut output.textures_delta;
        textures::validate(delta, limits.max_texture_dimension_2d as usize, |id| {
            self.textures.get(&id).map(textures::Texture::size)
        })?;
        if let Some((depth, mesh)) = world {
            mesh.check(target, depth, &self.textures, delta, limits.max_buffer_size)?;
        }
        let scale = output.pixels_per_point;
        ensure!(scale.is_finite() && scale > 0.0, "invalid UI scale");
        let primitives = if output.shapes.is_empty() {
            Vec::new()
        } else {
            context.tessellate(std::mem::take(&mut output.shapes), scale)
        };
        self.geometry.prepare(
            primitives,
            [target.width(), target.height()],
            scale,
            limits.max_buffer_size,
            |id| self.textures.contains_key(&id) || delta.set.contains_key(&id),
        )?;
        textures::upload(
            &self.device,
            &self.queue,
            &self.layout,
            &mut self.textures,
            delta,
        );
        let glyphs = world.map_or(0, |(depth, mesh)| {
            self.world.draw(
                world::Resources {
                    device: &self.device,
                    queue: &self.queue,
                    layout: &self.layout,
                    textures: &self.textures,
                },
                encoder,
                view,
                depth,
                mesh,
            )
        });
        if !self.geometry.draws.is_empty() {
            let vertices = write_buffer(
                &self.device,
                &self.queue,
                &mut self.vertices,
                w::BufferUsages::VERTEX,
                bytemuck::cast_slice(&self.geometry.vertices),
            );
            let indices = write_buffer(
                &self.device,
                &self.queue,
                &mut self.indices,
                w::BufferUsages::INDEX,
                bytemuck::cast_slice(&self.geometry.indices),
            );
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: w::Operations {
                        load: w::LoadOp::Load,
                        store: w::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), w::IndexFormat::Uint32);
            for draw in &self.geometry.draws {
                let [x, y, width, height] = draw.clip;
                pass.set_scissor_rect(x, y, width, height);
                pass.set_bind_group(0, &self.textures[&draw.texture].group, &[]);
                pass.draw_indexed(draw.indices.clone(), draw.base, 0..1);
            }
        }
        // The encoder holds required resources so the final draw and release can share a frame.
        for id in &delta.free {
            self.textures.remove(id);
        }
        Ok(glyphs)
    }
}

fn write_buffer<'a>(
    device: &w::Device,
    queue: &w::Queue,
    slot: &'a mut Option<w::Buffer>,
    usage: w::BufferUsages,
    bytes: &[u8],
) -> &'a w::Buffer {
    let len = bytes.len() as u64;
    if slot.as_ref().is_none_or(|buffer| buffer.size() < len) {
        *slot = Some(device.create_buffer(&w::BufferDescriptor {
            label: Some("egui"),
            size: len.next_power_of_two().min(device.limits().max_buffer_size),
            usage: usage | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
    }
    let buffer = slot.as_ref().expect("allocated UI buffer");
    queue.write_buffer(buffer, 0, bytes);
    buffer
}

fn pipeline(
    device: &w::Device,
    layout: &w::PipelineLayout,
    shader: &w::ShaderModule,
    format: w::TextureFormat,
) -> w::RenderPipeline {
    device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some("egui"),
        layout: Some(layout),
        vertex: w::VertexState {
            module: shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[Some(w::VertexBufferLayout {
                array_stride: size_of::<egui::epaint::Vertex>() as u64,
                step_mode: w::VertexStepMode::Vertex,
                attributes: &w::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4],
            })],
        },
        fragment: Some(w::FragmentState {
            module: shader,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(w::ColorTargetState {
                format,
                blend: Some(w::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: w::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
