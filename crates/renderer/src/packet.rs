use crate::Bounds;
use anyhow::{ensure, Result};
use exa_client_runtime::terrain::{Geometry, Groups};
use exa_client_session::mesh::{Mesh, Vertex};
use glam::Vec3;

/// Preserve f32 bits for position, normal, face colour, UV and occlusion. End with pattern and four face bytes.
pub type Packed = [u32; 14];

pub(crate) struct Packet<B> {
    pub buffer: Option<B>,
    pub bounds: Bounds,
    pub split: u32,
    pub count: u32,
    pub anchors: Groups,
    pub anchor_revision: u64,
}

fn pack(v: &Vertex, tag: u8, bounds: &mut Bounds) -> Result<Packed> {
    let p = Vec3::from(v.position);
    ensure!(p.is_finite(), "nonfinite terrain vertex");
    bounds.min = bounds.min.min(p);
    bounds.max = bounds.max.max(p);
    let [x, y, z] = v.position.map(f32::to_bits);
    let [nx, ny, nz] = v.normal.map(f32::to_bits);
    let [r, g, b] = v.color.map(f32::to_bits);
    let [u, t] = v.uv.map(f32::to_bits);
    let flags = u32::from_le_bytes([tag, v.face_occlusion, v.bevel_mask, 0]);
    let ao = v.occlusion.to_bits();
    Ok([x, y, z, nx, ny, nz, r, g, b, u, t, ao, v.pattern, flags])
}

impl<B> Packet<B> {
    pub fn upload(data: &Geometry, write: impl FnOnce(&[Packed]) -> Result<B>) -> Result<Self> {
        let count = u32::try_from(data.vertices())?;
        let mut vertices = Vec::with_capacity(count as usize);
        let mut bounds = Bounds {
            min: Vec3::splat(f32::INFINITY),
            max: Vec3::splat(f32::NEG_INFINITY),
        };
        let split;
        let anchors = match data {
            Geometry::Near {
                solid,
                water,
                anchors,
            } => {
                ensure!(
                    solid.faces.len() == solid.tags.len(),
                    "face and material tag mismatch"
                );
                ensure!(
                    water.vertices.len().is_multiple_of(3),
                    "missing water vertices"
                );
                // Reuse shared expansion for local furniture coordinates, winding and corner occlusion.
                let mut scratch = Mesh::default();
                for (face, &tag) in solid.faces.iter().zip(&solid.tags) {
                    scratch.vertices.clear();
                    face.append_to(&mut scratch);
                    for v in &scratch.vertices {
                        vertices.push(pack(v, tag, &mut bounds)?);
                    }
                }
                split = vertices.len() as u32;
                for v in &water.vertices {
                    vertices.push(pack(v, 255, &mut bounds)?);
                }
                anchors.clone()
            }
            Geometry::Far { mesh, .. } => {
                split = mesh.solid.vertices.len() as u32;
                for surface in [&mesh.solid, &mesh.water] {
                    ensure!(
                        surface.vertices.len().is_multiple_of(3),
                        "missing distant vertices"
                    );
                    for v in &surface.vertices {
                        vertices.push(pack(v, 255, &mut bounds)?);
                    }
                }
                Vec::new()
            }
            Geometry::Anchors(_) => {
                anyhow::bail!("anchors do not allocate separate terrain buffers")
            }
        };
        ensure!(
            vertices.len() == count as usize,
            "terrain vertex count mismatch"
        );
        let buffer = if vertices.is_empty() {
            None
        } else {
            Some(write(&vertices)?)
        };
        Ok(Self {
            buffer,
            bounds,
            split,
            count,
            anchors,
            anchor_revision: 0,
        })
    }
}
