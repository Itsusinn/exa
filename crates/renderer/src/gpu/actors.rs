//! Reuse one atlas per device and a single instance buffer per submitted view.
use super::{Draws, EquipmentDraws, ItemDraws, Objects, Renderer, DEPTH};
use crate::{
    actors::{
        debris::LIMIT,
        fleet::Key,
        hand::{Assembly, Glove},
        Actors, Counts, FleetDraws, Rig,
    },
    miniatures::{Key as Item, Model, Vertex as Point},
    Projection,
};
use anyhow::{ensure, Result};
use exa_client_runtime::controller::Camera;
use std::{collections::BTreeMap, ops::Range};
use wgpu::{self as w, util::DeviceExt, BufferUsages as B};

// The largest oriented template has six boxes. Reserve space for a target and its neighbor.
const CAPACITY: usize = LIMIT + 2 * 6;

type Vertex = [f32; 9];
type Row = [[f32; 4]; 3];

pub(super) fn buffers(particles: bool) -> [Option<w::VertexBufferLayout<'static>>; 2] {
    const POINT: &[w::VertexAttribute] =
        &w::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
    const JOINT: &[w::VertexAttribute] =
        &w::vertex_attr_array![3 => Float32x4, 4 => Float32x4, 5 => Float32x4];
    const PARTICLE: &[w::VertexAttribute] =
        &w::vertex_attr_array![3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4];
    [
        Some(w::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: w::VertexStepMode::Vertex,
            attributes: POINT,
        }),
        Some(w::VertexBufferLayout {
            array_stride: if particles {
                64
            } else {
                size_of::<Row>() as u64
            },
            step_mode: w::VertexStepMode::Instance,
            attributes: if particles { PARTICLE } else { JOINT },
        }),
    ]
}

pub(super) fn pipeline(
    device: &w::Device,
    format: w::TextureFormat,
    layout: &w::PipelineLayout,
    particles: bool,
    count: u32,
) -> w::RenderPipeline {
    let shader = device.create_shader_module(w::ShaderModuleDescriptor {
        label: Some("actors shading"),
        source: w::ShaderSource::Wgsl(
            concat!(
                include_str!("actors.wgsl"),
                "\n",
                include_str!("shadow.wgsl")
            )
            .into(),
        ),
    });
    let buffers = buffers(particles);
    device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some(if particles {
            "action fragments"
        } else {
            "articulated actors"
        }),
        layout: Some(layout),
        vertex: w::VertexState {
            module: &shader,
            entry_point: Some(if particles { "particle" } else { "vertex" }),
            compilation_options: Default::default(),
            buffers: &buffers,
        },
        fragment: Some(w::FragmentState {
            module: &shader,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &crate::gpu::tone::attachments(format, particles),
        }),
        primitive: w::PrimitiveState {
            front_face: w::FrontFace::Ccw,
            cull_mode: Some(w::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(w::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(!particles),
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
    })
}

fn vertex(v: &Point) -> Vertex {
    let [x, y, z] = v.position;
    let [nx, ny, nz] = v.normal;
    let [r, g, b] = v.linear_rgb();
    [x, y, z, nx, ny, nz, r, g, b]
}

struct Held {
    key: Item,
    vertices: w::Buffer,
    indices: w::Buffer,
    count: u32,
}

impl Held {
    fn new(device: &w::Device, model: &Model) -> Self {
        let vertices: Vec<_> = model.vertices.iter().map(vertex).collect();
        let upload = |usage, contents| {
            device.create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some("held miniature"),
                contents,
                usage,
            })
        };
        Self {
            key: model.key,
            vertices: upload(B::VERTEX, bytemuck::cast_slice(&vertices)),
            indices: upload(B::INDEX, bytemuck::cast_slice(&model.indices)),
            count: model.indices.len() as u32,
        }
    }
}

struct Part {
    base: i32,
    indices: Range<u32>,
    rows: Vec<Row>,
    shown: u32,
}

pub(super) struct Figures {
    vertices: w::Buffer,
    indices: w::Buffer,
    rigs: Vec<Range<usize>>,
    parts: Vec<Part>,
    models: BTreeMap<Key, usize>,
    fleet_start: usize,
    fleet: FleetDraws,
    glove_start: usize,
    held: Option<Held>,
    instances: Option<w::Buffer>,
    packed: Vec<Row>,
    particles: w::Buffer,
    visible: u32,
    guides: u32,
    cube: Part,
    counts: Counts,
}

impl Figures {
    pub fn new(device: &w::Device) -> Self {
        let mut points = Vec::<Vertex>::new();
        let mut indices = Vec::new();
        let mut parts = Vec::new();
        let mut append = |mesh: crate::miniatures::geometry::Mesh| {
            let base = points.len() as i32;
            let start = indices.len() as u32;
            points.extend(mesh.vertices.iter().map(vertex));
            indices.extend(mesh.indices);
            parts.push(Part {
                base,
                indices: start..indices.len() as u32,
                rows: Vec::new(),
                shown: 0,
            });
        };
        let mut rigs = Vec::new();
        let mut fleet_start = 0;
        for rig in Rig::ALL {
            assert_eq!(rig as usize, rigs.len());
            rigs.push(fleet_start..fleet_start + rig.count());
            for i in 0..rig.count() {
                append(rig.mesh(i));
            }
            fleet_start += rig.count();
        }
        let models: BTreeMap<_, _> = Key::catalog()
            .enumerate()
            .map(|(i, key)| {
                append(key.mesh());
                (key, fleet_start + i)
            })
            .collect();
        let glove_start = fleet_start + models.len();
        for glove in Glove::ALL {
            append(glove.mesh());
        }
        let mut cube = crate::miniatures::geometry::Mesh::default();
        cube.cube(glam::Vec3::ZERO, glam::Vec3::ONE, glam::Vec3::ONE);
        append(cube);
        let cube = parts.pop().expect("particle mesh");
        let particles = device.create_buffer(&w::BufferDescriptor {
            label: Some("action particles"),
            size: (CAPACITY * 64) as u64,
            mapped_at_creation: false,
            usage: B::VERTEX | B::COPY_DST,
        });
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
            parts,
            models,
            fleet_start,
            glove_start,
            held: None,
            fleet: FleetDraws::default(),
            instances: None,
            packed: Vec::new(),
            particles,
            cube,
            visible: 0,
            guides: 0,
            counts: Counts::default(),
        }
    }

    pub fn clear(&mut self) {
        self.instances = None;
        self.held = None;
        self.clear_rows();
    }

    fn clear_rows(&mut self) {
        for part in &mut self.parts {
            part.rows.clear();
        }
        self.packed.clear();
        self.visible = 0;
        self.guides = 0;
        self.counts = Counts::default();
        self.fleet = FleetDraws::default();
    }

    fn gather(
        &mut self,
        scene: &Actors,
        eye: glam::Vec3,
        visible: impl Fn(crate::Bounds) -> bool + Copy,
    ) -> (Counts, FleetDraws) {
        let people = scene.visit(eye, visible, |rig, pose| {
            for (part, matrix) in self.parts[self.rigs[rig as usize].clone()]
                .iter_mut()
                .zip(pose)
            {
                part.rows
                    .push(std::array::from_fn(|i| matrix.row(i).to_array()));
            }
        });
        let fleet = scene.visit_fleet(eye, visible, |key, matrix| {
            self.parts[self.models[&key]]
                .rows
                .push(std::array::from_fn(|i| matrix.row(i).to_array()));
        });
        (people, fleet)
    }

    fn prepare(
        &mut self,
        device: &w::Device,
        queue: &w::Queue,
        scene: &Actors,
        p: &Projection,
        hand: Option<Assembly>,
        cascade: Option<super::shadow::Cascade>,
    ) -> Result<()> {
        self.clear_rows();
        if scene.particle_count() > 0 || scene.aim.is_some() {
            let mut rows = [[[0.; 4]; 4]; CAPACITY];
            scene.visit_particles(p, |matrix, color| {
                rows[self.visible as usize] = [
                    matrix.row(0).to_array(),
                    matrix.row(1).to_array(),
                    matrix.row(2).to_array(),
                    color.to_array(),
                ];
                self.visible += 1;
            });
            if let Some(aim) = scene.aim {
                self.guides = guides(aim, p.eye, &mut rows[self.visible as usize..]);
            }
            let total = (self.visible + self.guides) as usize;
            if total > 0 {
                queue.write_buffer(&self.particles, 0, bytemuck::cast_slice(&rows[..total]));
            }
        }
        (self.counts, self.fleet) = self.gather(scene, p.eye, |b| p.intersects(b));
        let item = hand.and_then(|h| {
            let base = self.glove_start;
            for (piece, matrix) in [(h.glove, h.wrist), (Glove::Sleeve, h.sleeve)] {
                self.parts[base + piece as usize]
                    .rows
                    .push(std::array::from_fn(|i| matrix.row(i).to_array()));
            }
            h.item
        });
        // Visible instances form the prefix of each joint's range. Pose only
        // the extra off-camera casters, once for the entire shadow array.
        for part in &mut self.parts {
            part.shown = part.rows.len() as u32;
        }
        if let Some(light) = cascade {
            self.gather(scene, p.eye, |b| {
                !p.intersects(b) && light.overlaps(p.eye, b)
            });
        }
        for part in &self.parts {
            self.packed.extend_from_slice(&part.rows);
        }
        if let Some((model, matrix)) = item {
            if self.held.as_ref().is_none_or(|held| held.key != model.key) {
                self.held = Some(Held::new(device, model));
            }
            self.packed
                .push(std::array::from_fn(|i| matrix.row(i).to_array()));
        } else {
            self.held = None;
        }
        if self.packed.is_empty() {
            return Ok(());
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
        self.bind(pass, pipeline, buffer);
        let mut first = 0;
        draws.fleet = self.fleet;
        for (index, part) in self
            .parts
            .iter()
            .enumerate()
            .filter(|(_, part)| !part.rows.is_empty())
        {
            let end = first + part.rows.len() as u32;
            if part.shown == 0 {
                first = end;
                continue;
            }
            pass.draw_indexed(part.indices.clone(), part.base, first..first + part.shown);
            if index < self.fleet_start {
                draws.actor_calls += 1;
            } else if index < self.glove_start {
                draws.fleet.calls += 1;
            } else {
                draws.hand_calls += 1;
            }
            first = end;
        }
        if let Some(item) = &self.held {
            pass.set_vertex_buffer(0, item.vertices.slice(..));
            pass.set_index_buffer(item.indices.slice(..), w::IndexFormat::Uint16);
            pass.draw_indexed(0..item.count, 0, first..first + 1);
            draws.hand_calls += 1;
            first += 1;
        }
        debug_assert_eq!(first as usize, self.packed.len());
        draws.actors = self.counts;
    }

    fn bind(&self, pass: &mut w::RenderPass<'_>, pipeline: &w::RenderPipeline, buffer: &w::Buffer) {
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_vertex_buffer(1, buffer.slice(..));
        pass.set_index_buffer(self.indices.slice(..), w::IndexFormat::Uint16);
    }

    pub fn cast(&self, pass: &mut w::RenderPass<'_>, pipeline: &w::RenderPipeline) -> usize {
        let Some(buffer) = self.instances.as_ref().filter(|_| !self.packed.is_empty()) else {
            return 0;
        };
        self.bind(pass, pipeline, buffer);
        let mut first = 0;
        let mut calls = 0;
        for part in self.parts[..self.glove_start]
            .iter()
            .filter(|part| !part.rows.is_empty())
        {
            let end = first + part.rows.len() as u32;
            pass.draw_indexed(part.indices.clone(), part.base, first..end);
            first = end;
            calls += 1;
        }
        calls
    }

    pub fn draw_particles(
        &self,
        pass: &mut w::RenderPass<'_>,
        pipeline: &w::RenderPipeline,
        guides: &w::RenderPipeline,
        draws: &mut Draws,
    ) {
        if self.visible + self.guides == 0 {
            return;
        }
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_vertex_buffer(1, self.particles.slice(..));
        pass.set_index_buffer(self.indices.slice(..), w::IndexFormat::Uint16);
        if self.guides > 0 {
            pass.set_pipeline(guides);
            pass.draw_indexed(
                self.cube.indices.clone(),
                self.cube.base,
                self.visible..self.visible + self.guides,
            );
        }
        if self.visible > 0 {
            pass.set_pipeline(pipeline);
            pass.draw_indexed(self.cube.indices.clone(), self.cube.base, 0..self.visible);
        }
        draws.particles = self.visible as usize;
    }
}

// Reuse the particle cube and the tail of its instance buffer. Keep the cell offset
// camera-relative before adding fractional parts, including near the coordinate limit.
fn guides(
    aim: exa_client_runtime::industry::BlockHint,
    eye: glam::Vec3,
    rows: &mut [[[f32; 4]; 4]],
) -> u32 {
    use glam::Vec3;
    let mut count = 0;
    let mut append = |cell: [i32; 3], block, kind: f32| {
        let origin = Vec3::from(cell.map(|n| n as f32)) - eye;
        let mut emit = |low: Vec3, high: Vec3| {
            let size = high - low;
            let center = origin + (low + high) * 0.5;
            let inside = center.abs().cmple(size * 0.5).all();
            rows[count] = [
                [size.x, 0., 0., center.x],
                [0., size.y, 0., center.y],
                [0., 0., size.z, center.z],
                [kind, f32::from(inside), 0., 0.],
            ];
            count += 1;
        };
        if let Some(parts) = exa_protocol::block_parts(block) {
            for part in parts {
                emit(part.min.into(), part.max.into());
            }
        } else {
            emit(Vec3::ZERO, Vec3::ONE);
        }
    };
    append(aim.cell, aim.block, 0.);
    if let Some(p) = aim.place {
        append(p.cell, p.block, if p.blocked.is_some() { -1. } else { 1. });
    }
    count as u32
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
        let mut p = Projection::new(view.camera, view.size)?;
        let mut temporal = None;
        let target = match &self.fxaa {
            Some(aa) => {
                ensure!(
                    aa.size == view.size,
                    "FXAA source does not match the viewport"
                );
                &aa.source
            }
            None => {
                if let Some(aa) = &self.taa {
                    temporal = Some(aa.plan(self.publication, &view, &mut p, depth)?);
                    &aa.source
                } else {
                    color
                }
            }
        };
        // Both gust and flutter repeat at this period.
        self.lighting.wind_seconds = (view.seconds % (100. * std::f64::consts::TAU)) as f32;
        self.foliage
            .prepare(&self.queue, &self.terrain, p.eye, self.material.options);
        self.figures.prepare(
            &self.device,
            &self.queue,
            view.actors,
            &p,
            view.actors.assembly(view.camera, view.size),
            self.outer_cascade(p.eye),
        )?;
        if let Some(v) = &mut self.indirect {
            v.encode(&self.queue, encoder, p.eye, &self.lighting.light);
        }
        let mut draws = self.encode_scene(
            encoder,
            target,
            depth,
            p,
            Some(Objects {
                seconds: view.seconds,
                industrial: view.equipment,
                actors: true,
            }),
        )?;
        if let Some(aa) = &self.fxaa {
            aa.resolve(encoder, color);
            draws.0.fxaa_resolved = true;
            self.faults.check()?;
        } else if let (Some(aa), Some(step)) = (&mut self.taa, temporal) {
            draws.0.temporal_history = aa.resolve(&self.queue, encoder, color, step);
            draws.0.taa_resolved = true;
            self.faults.check()?;
        }
        Ok(draws)
    }
}

#[test]
fn oriented_guide_parts_fit_alongside_a_full_particle_pool() {
    use exa_client_runtime::industry::{BlockHint, Placement};
    use exa_protocol::{block_parts, valid_block};
    let eye = glam::vec3(-32767.5, 1.5, 4.5);
    let mut rows = [[[0.; 4]; 4]; CAPACITY - LIMIT];
    for block in (0..=u8::MAX).filter(|&b| valid_block(b)) {
        let Some(parts) = block_parts(block) else {
            continue;
        };
        let aim = BlockHint {
            cell: [-32768, 1, 1],
            block,
            harvest: None,
            place: Some(Placement {
                cell: [-32768, 1, 2],
                block,
                blocked: None,
            }),
        };
        assert_eq!(guides(aim, eye, &mut rows) as usize, 2 * parts.len());
        for (part, row) in parts.iter().zip(&rows[parts.len()..]) {
            for (axis, offset) in [-0.5, -0.5, -2.5].into_iter().enumerate() {
                assert_eq!(row[axis][axis], part.max[axis] - part.min[axis]);
                assert_eq!(
                    row[axis][3],
                    offset + (part.min[axis] + part.max[axis]) * 0.5
                );
            }
            assert_eq!(row[3][0], 1.);
        }
    }
}
