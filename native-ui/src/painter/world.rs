//! Share the UI atlas and draw single-sided readings against reversed world depth.

#[cfg(test)]
mod hardware;
#[cfg(test)]
mod tests;

use super::{write_buffer, Textures};
use crate::world_text::{Mesh, Vertex, MAX_QUADS};
use anyhow::{ensure, Result};
use egui::TexturesDelta;
use wgpu as w;

#[cfg(test)]
const FONT: egui::TextureId = egui::TextureId::Managed(0);
const DEPTH: w::TextureFormat = w::TextureFormat::Depth32Float;

#[derive(Default)]
pub(super) struct World {
    vertices: Option<w::Buffer>,
    indices: Option<w::Buffer>,
    pipeline: Option<(w::TextureFormat, bool, w::RenderPipeline)>,
}

struct Batch<'a> {
    vertices: &'a [Vertex],
    indices: &'a [u32],
}

impl Batch<'_> {
    fn validate(&self, atlas: Option<[usize; 2]>, limit: u64) -> Result<usize> {
        let count = self.vertices.len() / 4;
        ensure!(
            count <= MAX_QUADS
                && self.vertices.len() == count * 4
                && self.indices.len() == count * 6,
            "invalid world text mesh size"
        );
        ensure!(
            size_of_val(self.vertices) as u64 <= limit && size_of_val(self.indices) as u64 <= limit,
            "world text buffer limit exceeded"
        );
        if count == 0 {
            return Ok(0);
        }
        let [width, height] =
            atlas.ok_or_else(|| anyhow::anyhow!("missing current font atlas for world text"))?;
        for v in self.vertices {
            ensure!(
                v[..4].iter().all(|x| x.is_finite())
                    && (0.0..=width as f32).contains(&v[4])
                    && (0.0..=height as f32).contains(&v[5])
                    && v[6..].iter().all(|x| (0.0..=1.0).contains(x)),
                "invalid world text position or colour"
            );
        }
        for (i, quad) in self.indices.as_chunks::<6>().0.iter().enumerate() {
            let base = i as u32 * 4;
            ensure!(
                quad.iter().all(|i| (base..base + 4).contains(i)),
                "invalid world text index"
            );
        }
        Ok(count)
    }
}

// Texture updates passed common preflight. Patches preserve size and frees wait for both passes.
fn atlas_size(
    id: egui::TextureId,
    delta: &TexturesDelta,
    current: Option<[usize; 2]>,
) -> Option<[usize; 2]> {
    delta
        .set
        .get(&id)
        .and_then(|changes| changes.iter().rev().find(|change| change.pos.is_none()))
        .map(|change| change.image.size())
        .or(current)
}

impl Mesh {
    pub(super) fn check(
        &self,
        color: &w::Texture,
        depth: &w::TextureView,
        textures: &Textures,
        delta: &TexturesDelta,
        limit: u64,
    ) -> Result<()> {
        let depth = depth.texture();
        ensure!(
            depth.format() == DEPTH
                && depth.dimension() == w::TextureDimension::D2
                && depth.size() == color.size()
                && depth.mip_level_count() == 1
                && depth.sample_count() == 1
                && depth.usage().contains(w::TextureUsages::RENDER_ATTACHMENT),
            "world text requires single-sample Depth32Float matching the colour target"
        );
        let id = self.texture_id();
        let atlas = atlas_size(
            id,
            delta,
            textures.get(&id).map(super::textures::Texture::size),
        );
        Batch {
            vertices: self.vertices(),
            indices: self.indices(),
        }
        .validate(atlas, limit)
        .map(|_| ())
    }
}

// Atlas v increases downward. Degenerate whitespace glyphs cannot determine batch facing.
fn winding(vertices: &[Vertex], indices: &[u32]) -> Option<bool> {
    indices.as_chunks::<3>().0.iter().find_map(|triangle| {
        let [a, b, c] = std::array::from_fn(|i| vertices[triangle[i] as usize]);
        let area = (b[4] - a[4]) * (c[5] - a[5]) - (b[5] - a[5]) * (c[4] - a[4]);
        // Test projected degeneracy without dividing by w even for triangles crossing the near plane.
        let projected = a[0] * (b[1] * c[3] - c[1] * b[3])
            + b[0] * (c[1] * a[3] - a[1] * c[3])
            + c[0] * (a[1] * b[3] - b[1] * a[3]);
        (area != 0. && projected != 0.).then_some(area > 0.)
    })
}

impl World {
    pub(super) fn draw(
        &mut self,
        painter: Resources<'_>,
        encoder: &mut w::CommandEncoder,
        view: &w::TextureView,
        depth: &w::TextureView,
        batch: &Mesh,
    ) -> usize {
        let Resources {
            device,
            queue,
            layout,
            textures,
        } = painter;
        let format = view.texture().format();
        let Some(clockwise) = winding(batch.vertices(), batch.indices()) else {
            return 0;
        };
        if self
            .pipeline
            .as_ref()
            .is_none_or(|(f, cw, _)| *f != format || *cw != clockwise)
        {
            self.pipeline = Some((
                format,
                clockwise,
                pipeline(device, layout, format, clockwise),
            ));
        }
        let vertices = write_buffer(
            device,
            queue,
            &mut self.vertices,
            w::BufferUsages::VERTEX,
            bytemuck::cast_slice(batch.vertices()),
        );
        let indices = write_buffer(
            device,
            queue,
            &mut self.indices,
            w::BufferUsages::INDEX,
            bytemuck::cast_slice(batch.indices()),
        );
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("instrument readings"),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: w::Operations {
                    load: w::LoadOp::Load,
                    store: w::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(w::Operations {
                    load: w::LoadOp::Load,
                    store: w::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline.as_ref().unwrap().2);
        pass.set_bind_group(0, &textures[&batch.texture_id()].group, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), w::IndexFormat::Uint32);
        pass.draw_indexed(0..batch.indices().len() as u32, 0, 0..1);
        batch.indices().len() / 6
    }
}

pub(super) struct Resources<'a> {
    pub device: &'a w::Device,
    pub queue: &'a w::Queue,
    pub layout: &'a w::BindGroupLayout,
    pub textures: &'a Textures,
}

fn pipeline(
    device: &w::Device,
    atlas: &w::BindGroupLayout,
    format: w::TextureFormat,
    clockwise: bool,
) -> w::RenderPipeline {
    let layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
        bind_group_layouts: &[Some(atlas)],
        ..Default::default()
    });
    let shader = device.create_shader_module(w::include_wgsl!("world/text.wgsl"));
    device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some("instrument readings"),
        layout: Some(&layout),
        vertex: w::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[Some(w::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: w::VertexStepMode::Vertex,
                attributes: &w::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Float32x4],
            })],
        },
        fragment: Some(w::FragmentState {
            module: &shader,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(w::ColorTargetState {
                format,
                blend: Some(w::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: w::ColorWrites::ALL,
            })],
        }),
        primitive: w::PrimitiveState {
            front_face: if clockwise {
                w::FrontFace::Cw
            } else {
                w::FrontFace::Ccw
            },
            cull_mode: Some(w::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(w::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(false),
            depth_compare: Some(w::CompareFunction::GreaterEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
