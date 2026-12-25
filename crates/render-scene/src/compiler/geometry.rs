use anyhow::{ensure, Result};
use exa_client::mesh::{TerrainMesh, Vertex};
use exa_render_capture::gallery::Gallery;
use exa_render_scene::*;
use std::{collections::BTreeMap, time::Instant};

#[derive(Default, serde::Serialize)]
pub struct Encoding {
    pub terrain_ns: u128,
    surface_hash_ns: u128,
    encoded_bytes: usize,
    new_bytes: usize,
}

#[derive(Default)]
pub struct Geometry {
    pub bytes: Vec<u8>,
    pub surfaces: Vec<Surface>,
    cache: BTreeMap<(bool, String), usize>,
}

fn floats<const N: usize>(data: &mut Vec<u8>, values: impl Iterator<Item = [f32; N]>) {
    for value in values {
        for x in value {
            data.extend_from_slice(&x.to_le_bytes());
        }
    }
}
fn linear(c: f32) -> f32 {
    if c < 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
impl Geometry {
    pub fn terrain(&mut self, mesh: TerrainMesh, cost: &mut Encoding) -> Result<Vec<usize>> {
        let mut ids = Vec::new();
        for (water, surface) in [(false, mesh.solid), (true, mesh.water)] {
            let (quads, tail) = surface.vertices.as_chunks::<6>();
            ensure!(tail.is_empty(), "partial terrain face");
            let mut corners = Vec::<&Vertex>::new();
            for q in quads {
                // CPU triangles 021,032 share corners 0 and 2. Keep original attributes.
                corners.extend([&q[0], &q[2], &q[1], &q[4]]);
            }
            let n = corners.len();
            if n == 0 {
                continue;
            }
            let mut data = Vec::with_capacity(n * 62);
            floats(&mut data, corners.iter().map(|v| v.position));
            floats(&mut data, corners.iter().map(|v| v.normal));
            floats(&mut data, corners.iter().map(|v| v.uv));
            floats(
                &mut data,
                corners.iter().map(|v| {
                    let [r, g, b] = v.color.map(linear);
                    [r, g, b, 1.]
                }),
            );
            floats(
                &mut data,
                corners.iter().map(|v| [v.pattern as f32, v.occlusion]),
            );
            for base in (0..n as u32).step_by(4) {
                for i in [0, 1, 2, 0, 2, 3] {
                    data.extend_from_slice(&(base + i).to_le_bytes());
                }
            }
            cost.encoded_bytes += data.len();
            let start = Instant::now();
            let key = (water, sha256(&data));
            cost.surface_hash_ns += start.elapsed().as_nanos();
            if let Some(&id) = self.cache.get(&key) {
                ids.push(id);
                continue;
            }
            let id = self.surfaces.len();
            self.cache.insert(key, id);
            ids.push(id);
            self.surfaces.push(Surface {
                offset: self.bytes.len(),
                vertices: n,
                indices: n / 4 * 6,
                material: if water {
                    Material::Water
                } else {
                    Material::Solid
                },
            });
            ensure!(self.bytes.len() + data.len() <= MAX_BYTES, "buffer limit");
            cost.new_bytes += data.len();
            self.bytes.extend(data);
        }
        Ok(ids)
    }
    pub fn gallery(
        &mut self,
        g: &Gallery,
        resources: &mut Vec<Resource>,
        session: u32,
        network_epoch: u32,
    ) -> Result<Vec<usize>> {
        let start = resources.len();
        for (i, m) in g.meshes.iter().enumerate() {
            let first = self.surfaces.len();
            for s in &m.surfaces {
                ensure!(s.uv.len() == s.positions.len());
                let a = &s.material;
                self.surfaces.push(Surface {
                    offset: self.bytes.len(),
                    vertices: s.positions.len(),
                    indices: s.triangles().len() * 3,
                    material: Material::Industrial {
                        name: a.name.clone(),
                        albedo_linear: a.albedo_linear,
                        metallic: a.metallic,
                        roughness: a.roughness,
                    },
                });
                floats(&mut self.bytes, s.positions.iter().copied());
                floats(&mut self.bytes, s.normals.iter().copied());
                floats(&mut self.bytes, s.uv.iter().copied());
                for index in s.triangles().flatten() {
                    self.bytes.extend_from_slice(&(index as u32).to_le_bytes());
                }
            }
            resources.push(Resource {
                session,
                network_epoch,
                surfaces: (first..self.surfaces.len()).collect(),
                key: Key::Gallery {
                    device: m.kind,
                    translations: std::array::from_fn(|row| g.instances[row * 6 + i].translation),
                },
            });
        }
        ensure!(self.bytes.len() <= MAX_BYTES);
        Ok((start..resources.len()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terrain_corners_water_and_dedup() -> Result<()> {
        let mut g = Geometry::default();
        for pass in 0..2 {
            let mut mesh = TerrainMesh::default();
            // Even identical, recolored surfaces need separate materials and cache keys.
            for surface in [&mut mesh.solid, &mut mesh.water] {
                surface.block_face([0.; 3], [1.; 3], 3, [0.5; 3], 2);
            }
            let mut cost = Encoding::default();
            assert_eq!(g.terrain(mesh, &mut cost)?, [0, 1]);
            assert_eq!(cost.encoded_bytes, 8 * 62);
            assert_eq!(cost.new_bytes, if pass == 0 { 8 * 62 } else { 0 });
        }
        assert_eq!(g.surfaces.len(), 2);
        assert!(matches!(g.surfaces[0].material, Material::Solid));
        assert!(matches!(g.surfaces[1].material, Material::Water));
        let mut cost = Encoding::default();
        assert!(g.terrain(TerrainMesh::default(), &mut cost)?.is_empty());
        assert_eq!(cost.encoded_bytes, 0);
        Ok(())
    }
}
