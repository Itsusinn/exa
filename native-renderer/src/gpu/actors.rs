//! Reuse one atlas per device and a single instance buffer per submitted view.
use super::{Draws, EquipmentDraws, ItemDraws, Objects, Renderer, DEPTH};
use crate::{
    actors::{Actors, Counts, Rig},
    Projection,
};
use anyhow::{ensure, Result};
use exa_native_client::controller::Camera;
use std::ops::Range;
use wgpu::{self as w, util::DeviceExt, BufferUsages as B};

type Vertex = [f32; 9];
type Row = [[f32; 4]; 3];

pub(super) fn pipeline(
    device: &w::Device,
    format: w::TextureFormat,
    layout: &w::PipelineLayout,
) -> w::RenderPipeline {
    let shader = device.create_shader_module(w::include_wgsl!("actors.wgsl"));
    let buffers = [
        Some(w::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: w::VertexStepMode::Vertex,
            attributes: &w::vertex_attr_array![
                0 => Float32x3, 1 => Float32x3, 2 => Float32x3
            ],
        }),
        Some(w::VertexBufferLayout {
            array_stride: size_of::<Row>() as u64,
            step_mode: w::VertexStepMode::Instance,
            attributes: &w::vertex_attr_array![3 => Float32x4, 4 => Float32x4, 5 => Float32x4],
        }),
    ];
    device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some("articulated actors"),
        layout: Some(layout),
        vertex: w::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &buffers,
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
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

struct Part {
    base: i32,
    indices: Range<u32>,
    rows: Vec<Row>,
}

pub(super) struct Figures {
    vertices: w::Buffer,
    indices: w::Buffer,
    rigs: Vec<Vec<Part>>,
    instances: Option<w::Buffer>,
    packed: Vec<Row>,
    counts: Counts,
}

impl Figures {
    pub fn new(device: &w::Device) -> Self {
        let mut points = Vec::<Vertex>::new();
        let mut indices = Vec::new();
        let mut rigs = Vec::new();
        for rig in Rig::ALL {
            assert_eq!(rig as usize, rigs.len());
            let mut parts = Vec::new();
            for i in 0..rig.count() {
                let mesh = rig.mesh(i);
                let base = points.len() as i32;
                let start = indices.len() as u32;
                for v in mesh.vertices {
                    let [x, y, z] = v.position;
                    let [nx, ny, nz] = v.normal;
                    let [r, g, b] = v.linear_rgb();
                    points.push([x, y, z, nx, ny, nz, r, g, b]);
                }
                indices.extend(mesh.indices);
                parts.push(Part {
                    base,
                    indices: start..indices.len() as u32,
                    rows: Vec::new(),
                });
            }
            rigs.push(parts);
        }
        let buffer = |label, usage, contents| {
            device.create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some(label),
                usage,
                contents,
            })
        };
        Self {
            vertices: buffer("actor vertices", B::VERTEX, bytemuck::cast_slice(&points)),
            indices: buffer("actor indices", B::INDEX, bytemuck::cast_slice(&indices)),
            rigs,
            instances: None,
            packed: Vec::new(),
            counts: Counts::default(),
        }
    }

    pub fn clear(&mut self) {
        self.instances = None;
        self.clear_rows();
    }

    fn clear_rows(&mut self) {
        for part in self.rigs.iter_mut().flatten() {
            part.rows.clear();
        }
        self.packed.clear();
        self.counts = Counts::default();
    }

    fn prepare(
        &mut self,
        device: &w::Device,
        queue: &w::Queue,
        scene: &Actors,
        p: &Projection,
    ) -> Result<()> {
        self.clear_rows();
        self.counts = scene.visit(p, |rig, pose| {
            for (part, matrix) in self.rigs[rig as usize].iter_mut().zip(pose) {
                part.rows
                    .push(std::array::from_fn(|i| matrix.row(i).to_array()));
            }
        });
        if self.counts.total() == 0 {
            return Ok(());
        }
        for part in self.rigs.iter().flatten() {
            self.packed.extend_from_slice(&part.rows);
        }
        let data = bytemuck::cast_slice(&self.packed);
        let size = data.len() as u64;
        if self
            .instances
            .as_ref()
            .is_none_or(|buffer| buffer.size() < size)
        {
            let limit = device.limits().max_buffer_size;
            ensure!(size <= limit, "actor buffer exceeds device capacity");
            self.instances = Some(device.create_buffer(&w::BufferDescriptor {
                label: Some("actor joint transforms"),
                size: size.next_power_of_two().min(limit),
                mapped_at_creation: false,
                usage: B::VERTEX | B::COPY_DST,
            }));
        }
        if let Some(buffer) = &self.instances {
            queue.write_buffer(buffer, 0, data);
        }
        Ok(())
    }

    pub fn draw(
        &self,
        pass: &mut w::RenderPass<'_>,
        pipeline: &w::RenderPipeline,
        draws: &mut Draws,
    ) {
        let Some(buffer) = self.instances.as_ref().filter(|_| !self.packed.is_empty()) else {
            return;
        };
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_vertex_buffer(1, buffer.slice(..));
        pass.set_index_buffer(self.indices.slice(..), w::IndexFormat::Uint16);
        let mut first = 0;
        for part in self
            .rigs
            .iter()
            .flatten()
            .filter(|part| !part.rows.is_empty())
        {
            let end = first + part.rows.len() as u32;
            pass.draw_indexed(part.indices.clone(), part.base, first..end);
            draws.actor_calls += 1;
            first = end;
        }
        debug_assert_eq!(first as usize, self.packed.len());
        draws.actors = self.counts;
    }
}

pub struct WorldView<'a> {
    pub camera: Camera,
    pub size: [u32; 2],
    pub seconds: f64,
    pub equipment: bool,
    pub actors: &'a Actors,
}

impl Renderer {
    pub fn clear_actors(&mut self) {
        self.figures.clear();
    }

    /// Pack and draw joints from this publication only, before devices, previews and water.
    pub fn encode_world(
        &mut self,
        encoder: &mut w::CommandEncoder,
        color: &w::TextureView,
        depth: &w::TextureView,
        view: WorldView<'_>,
    ) -> Result<(Draws, ItemDraws, EquipmentDraws)> {
        self.faults.check()?;
        ensure!(
            view.seconds.is_finite() && view.seconds >= 0.,
            "invalid item time"
        );
        ensure!(
            !view.equipment || self.equipment.is_some(),
            "industrial parts not installed"
        );
        let p = Projection::new(view.camera, view.size)?;
        self.figures
            .prepare(&self.device, &self.queue, view.actors, &p)?;
        self.encode_scene(
            encoder,
            color,
            depth,
            p,
            Some(Objects {
                seconds: view.seconds,
                industrial: view.equipment,
                actors: true,
            }),
        )
    }
}
