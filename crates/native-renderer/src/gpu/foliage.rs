//! Instanced near vegetation. Solid voxels and the authoritative model stay unchanged.
use crate::{Bounds, Terrain};
use glam::Vec3;
use std::ops::Range;
use wgpu::{self as w, util::DeviceExt, BufferUsages as B};

mod mesh;
mod selection;
#[cfg(test)]
mod tests;

const BATCHES: usize = 512;
const PER_BATCH: usize = 256;
type Instance = [f32; 8];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Broadleaf,
    Birch,
    Pine,
    Grass,
    Flower,
    Shrub,
    Pebble,
    Litter,
    Straw,
    Rush,
    FrostRock,
}
use Kind::*;

const ASSETS: [(&str, Kind, f32); 11] = [
    ("broadleaf", Broadleaf, 0.032),
    ("birch", Birch, 0.032),
    ("pine", Pine, 0.032),
    ("grass", Grass, 0.055),
    ("flower", Flower, 0.043),
    ("shrub", Shrub, 0.032),
    ("pebble", Pebble, 0.),
    ("litter", Litter, 0.),
    ("straw", Straw, 0.021),
    ("rush", Rush, 0.040),
    ("frost_rock", FrostRock, 0.),
];
impl Kind {
    fn parse(name: &str) -> Option<Self> {
        ASSETS.iter().find(|a| a.0 == name).map(|a| a.1)
    }
}

fn instance(p: [f32; 3], kind: Kind) -> Instance {
    // Use world coordinates only. Reordering or replacing a batch cannot change its phase.
    let mut h = 0x811c9dc5_u32;
    for v in p {
        h = (h ^ v.to_bits()).wrapping_mul(0x01000193);
    }
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846ca68b);
    let [angle, size, phase, tint] = (h ^ (h >> 16)).to_le_bytes();
    let scale = 0.8 + 0.4 * size as f32 / 255.;
    let (s, c) = (angle as f32 * std::f32::consts::TAU / 256.).sin_cos();
    // Encode crowns with a negative bend coefficient.
    let bend = ASSETS[kind as usize].2;
    [
        p[0],
        p[1],
        p[2],
        if matches!(kind, Broadleaf | Birch | Pine) {
            -bend
        } else {
            bend
        },
        s * scale,
        c * scale,
        phase as f32 / 255.,
        tint as f32 / 255.,
    ]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vegetation {
    pub pending: usize,
    pub uploads: usize,
    pub batches: usize,
    pub instances: usize,
    pub capped: bool,
    pub calls: usize,
    pub submitted: usize,
}

pub(super) struct Foliage {
    vertices: w::Buffer,
    models: [Range<u32>; ASSETS.len()],
    instances: w::Buffer,
    selection: selection::Selection,
    uploads: usize,
}

impl Foliage {
    pub fn new(device: &w::Device) -> Self {
        let mut mesh = mesh::Mesh::default();
        let models = ASSETS.map(|(_, kind, _)| mesh.append(kind));
        let vertices = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("foliage mesh atlas"),
            contents: bytemuck::cast_slice(&mesh.0),
            usage: B::VERTEX,
        });
        let instances = device.create_buffer(&w::BufferDescriptor {
            label: Some("near foliage batches"),
            size: (BATCHES * PER_BATCH * size_of::<Instance>()) as u64,
            usage: B::VERTEX | B::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            vertices,
            models,
            instances,
            selection: Default::default(),
            uploads: 0,
        }
    }

    pub fn clear(&mut self) {
        self.selection = Default::default();
        self.uploads = 0;
    }

    pub fn prepare(
        &mut self,
        queue: &w::Queue,
        terrain: &Terrain<w::Buffer>,
        eye: Vec3,
        options: super::MaterialOptions,
    ) {
        if !options.vegetation {
            self.clear();
            return;
        }
        self.selection
            .select(terrain.anchor_sources(), eye, options.v4);
        self.uploads = self.selection.upload(|kind, slot, points| {
            let mut data = [[0.; 8]; PER_BATCH];
            for (out, &p) in data.iter_mut().zip(points) {
                *out = instance(p, kind);
            }
            queue.write_buffer(
                &self.instances,
                slot as u64 * (PER_BATCH * size_of::<Instance>()) as u64,
                bytemuck::cast_slice(&data[..points.len()]),
            );
        });
    }

    #[cfg(test)]
    pub(super) fn has_point(&self, point: [f32; 3]) -> bool {
        self.selection
            .live
            .values()
            .any(|b| b.points.contains(&point))
    }

    pub fn residency(&self) -> Vegetation {
        Vegetation {
            pending: self.selection.pending(),
            uploads: self.uploads,
            batches: self.selection.live.len(),
            instances: self.selection.live.values().map(|b| b.points.len()).sum(),
            capped: self.selection.capped,
            ..Default::default()
        }
    }
    pub fn draw(
        &self,
        pass: &mut w::RenderPass<'_>,
        pipeline: &w::RenderPipeline,
        visible: impl Fn(Bounds) -> bool,
    ) -> Vegetation {
        let mut stats = self.residency();
        for (&(ticket, _, kind), batch) in &self.selection.live {
            let exa_native_client::terrain::Ticket::Near { origin, .. } = ticket else {
                continue;
            };
            let corner = Vec3::from_array(origin.map(|n| n as f32));
            if !visible(Bounds {
                min: corner - Vec3::ONE,
                max: corner + Vec3::splat(17.),
            }) {
                continue;
            }
            if stats.calls == 0 {
                pass.set_pipeline(pipeline);
                pass.set_vertex_buffer(0, self.vertices.slice(..));
                pass.set_vertex_buffer(1, self.instances.slice(..));
            }
            let start = batch.slot * PER_BATCH as u32;
            pass.draw(
                self.models[kind as usize].clone(),
                start..start + batch.points.len() as u32,
            );
            stats.calls += 1;
            stats.submitted += batch.points.len();
        }
        stats
    }
}

pub(super) const BUFFERS: [Option<w::VertexBufferLayout<'static>>; 2] = [
    Some(w::VertexBufferLayout {
        array_stride: size_of::<mesh::Vertex>() as u64,
        step_mode: w::VertexStepMode::Vertex,
        attributes: &w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x4],
    }),
    Some(w::VertexBufferLayout {
        array_stride: size_of::<Instance>() as u64,
        step_mode: w::VertexStepMode::Instance,
        attributes: &w::vertex_attr_array![3=>Float32x4,4=>Float32x4],
    }),
];
