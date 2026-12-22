use super::{Projection, Row};
use crate::{gpu::DEPTH, miniatures::Model};
use wgpu::{self as w, util::DeviceExt, BufferUsages as B};

pub(in crate::gpu) struct Pipeline {
    pub render: w::RenderPipeline,
    srgb: bool,
}

pub(super) struct Mesh {
    model: &'static Model,
    vertices: w::Buffer,
    indices: w::Buffer,
    uniform: w::Buffer,
    group: w::BindGroup,
    srgb: bool,
}

type Vertex = [f32; 12];
type Uniform = [f32; 52];

pub(in crate::gpu) const BUFFERS: [Option<w::VertexBufferLayout<'static>>; 2] = [
    Some(w::VertexBufferLayout {
        array_stride: size_of::<Vertex>() as u64,
        step_mode: w::VertexStepMode::Vertex,
        attributes: &w::vertex_attr_array![
            0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x2, 4 => Float32
        ],
    }),
    Some(w::VertexBufferLayout {
        array_stride: size_of::<Row>() as u64,
        step_mode: w::VertexStepMode::Instance,
        attributes: &w::vertex_attr_array![5 => Float32x3, 6 => Uint32x2],
    }),
];

impl Pipeline {
    pub fn new(device: &w::Device, format: w::TextureFormat, count: u32) -> Self {
        let shader = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("items shading"),
            source: w::ShaderSource::Wgsl(
                concat!(
                    include_str!("placement.wgsl"),
                    "\n",
                    include_str!("items.wgsl"),
                    "\n",
                    include_str!("../shadow.wgsl")
                )
                .into(),
            ),
        });

        // Explicit layouts keep existing mesh bind groups compatible across sample counts.
        let group = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("ground item uniforms"),
            entries: &[w::BindGroupLayoutEntry {
                binding: 0,
                visibility: w::ShaderStages::VERTEX_FRAGMENT,
                ty: w::BindingType::Buffer {
                    ty: w::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&group), Some(&crate::gpu::shadow::layout(device))],
            ..Default::default()
        });
        let render = device.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("ground items"),
            layout: Some(&layout),
            vertex: w::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &BUFFERS,
            },
            fragment: Some(w::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: w::PrimitiveState {
                front_face: w::FrontFace::Ccw,
                cull_mode: Some(w::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(w::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(w::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: w::MultisampleState {
                count,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        Self {
            render,
            srgb: format.has_srgb_suffix(),
        }
    }

    pub(super) fn upload(&self, device: &w::Device, model: &'static Model) -> Mesh {
        let data: Vec<Vertex> = model
            .vertices
            .iter()
            .map(|v| {
                let [x, y, z] = v.position;
                let [nx, ny, nz] = v.normal;
                let [r, g, b] = v.linear_rgb();
                [
                    x,
                    y,
                    z,
                    nx,
                    ny,
                    nz,
                    r,
                    g,
                    b,
                    v.uv[0],
                    v.uv[1],
                    v.pattern as f32,
                ]
            })
            .collect();
        let buffer = |usage, contents| {
            device.create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some("item mesh"),
                contents,
                usage,
            })
        };
        let uniform = device.create_buffer(&w::BufferDescriptor {
            label: Some("item transforms and materials"),
            size: size_of::<Uniform>() as u64,
            usage: B::UNIFORM | B::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&w::BindGroupDescriptor {
            label: None,
            layout: &self.render.get_bind_group_layout(0),
            entries: &[w::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Mesh {
            model,
            vertices: buffer(B::VERTEX, bytemuck::cast_slice(&data)),
            indices: buffer(B::INDEX, bytemuck::cast_slice(&model.indices)),
            uniform,
            group,
            srgb: self.srgb,
        }
    }
}

impl Mesh {
    pub fn prepare(&self, queue: &w::Queue, p: &Projection, seconds: f64, light: &[f32; 12]) {
        let mut data: Uniform = [0.; 52];
        data[..16].copy_from_slice(&p.clip_from_relative.to_cols_array());
        data[16..32].copy_from_slice(&self.model.ground_local(seconds).to_cols_array());
        data[32..35].copy_from_slice(&p.eye.to_array());
        data[35] = if self.srgb { 1. } else { 0. };
        data[36] = self.model.material.metallic;
        data[37] = self.model.material.roughness;
        data[38] = super::cache::phase(seconds);
        data[39] = if self.model.key == super::Key::Remains {
            0.
        } else {
            1.
        };
        data[40..].copy_from_slice(light);
        queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&data));
    }

    pub fn draw(
        &self,
        pass: &mut w::RenderPass<'_>,
        instances: &w::Buffer,
        count: u32,
        group: u32,
    ) {
        pass.set_bind_group(group, &self.group, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_vertex_buffer(1, instances.slice(..));
        pass.set_index_buffer(self.indices.slice(..), w::IndexFormat::Uint16);
        pass.draw_indexed(0..self.model.indices.len() as u32, 0, 0..count);
    }
}
