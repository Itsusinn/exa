use crate::Bounds;
use anyhow::{ensure, Result};
use exa_client::mesh::{Mesh, Vertex};
use exa_native_client::terrain::{Geometry, Groups};
use glam::Vec3;

/// 位置、法线、面色、UV、遮蔽各按 f32 原位保存，末两字为图案和四个字节的面属性。
pub type Packed = [u32; 14];

pub(crate) struct Packet<B> {
    pub buffer: Option<B>,
    pub bounds: Bounds,
    pub split: u32,
    pub count: u32,
    pub anchors: Groups,
}

fn pack(v: &Vertex, tag: u8, bounds: &mut Bounds) -> Result<Packed> {
    let p = Vec3::from(v.position);
    ensure!(p.is_finite(), "非有限的地形顶点");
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
        let mut split = 0;
        let anchors = match data {
            Geometry::Near {
                solid,
                water,
                anchors,
            } => {
                ensure!(solid.faces.len() == solid.tags.len(), "面与材质标签不匹配");
                ensure!(water.vertices.len().is_multiple_of(3), "水面缺少顶点");
                // 复用共享展开逻辑，包括家具局部坐标、三角形绕序和角遮蔽。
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
                let (triangles, tail) = mesh.vertices.as_chunks::<3>();
                ensure!(tail.is_empty(), "远景缺少顶点");
                // 远景共享网格已经在世界坐标下展开。按完整三角形分组，避免把无图案
                // 的未知方块当成水。颜色和编号对应 client::presentation::terrain_finish。
                for water in [false, true] {
                    for tri in triangles {
                        let is_water = tri[0].pattern == 0 && tri[0].color == [0.29, 0.49, 0.58];
                        if is_water == water {
                            for v in tri {
                                vertices.push(pack(v, 255, &mut bounds)?);
                            }
                        }
                    }
                    if !water {
                        split = vertices.len() as u32;
                    }
                }
                Vec::new()
            }
            Geometry::Anchors(_) => anyhow::bail!("锚点不单独创建地形缓冲"),
        };
        ensure!(vertices.len() == count as usize, "地形顶点数量不一致");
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
        })
    }
}
