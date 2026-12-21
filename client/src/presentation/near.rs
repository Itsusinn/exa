//! 近区段的 CPU 网格与植被。宿主每帧在会话更新后先调用 [Near::take_dirty]，
//! 按上传预算消费 [Near::take]，再用 [Near::schedule] 补充任务。
//! 空段同样完成交接。仅更新锚点时保留已上传的地形，卸载时移除整段。
//! 近远景覆盖和 GPU 上传由宿主在实际接收后确认。
use super::{visit_terrain_faces, TerrainFace};
use crate::{mesh::Mesh, session::Model};

mod scheduler;
mod vegetation;
pub use scheduler::{Near, Output};
pub use vegetation::Anchors;

#[cfg(test)]
mod tests;

type Origin = [i32; 3];

/// 近区实体面尚未展开为顶点。每面一个同下标标签，水面另存。
#[derive(Default)]
pub struct SolidFaces {
    pub faces: Vec<TerrainFace>,
    pub tags: Vec<u8>,
}

/// 低五位为方块，三位环境标记依次表示水平邻水、上覆草地和水平邻苔石。
/// 水、家具等无地形标签的表面保留 255。
pub const BESIDE_WATER: u8 = 1 << 5;
pub const GRASS_ABOVE: u8 = 1 << 6;
pub const BESIDE_MOSS: u8 = 1 << 7;

pub fn terrain_tag(neighbors: [u8; 6], block: u8) -> u8 {
    use exa_protocol::{AIR, GRASS, MOSS_STONE, WATER};
    if matches!(block, AIR | WATER)
        || exa_protocol::block_parts(block).is_some()
        || !exa_protocol::valid_block(block)
    {
        return u8::MAX;
    }
    let mut tag = block;
    for i in [0, 1, 4, 5] {
        tag |= match neighbors[i] {
            WATER => BESIDE_WATER,
            MOSS_STONE => BESIDE_MOSS,
            _ => 0,
        };
    }
    if neighbors[3] == GRASS {
        tag |= GRASS_ABOVE;
    }
    tag
}

/// 同步采样已驻留的段，与后台任务共用面顺序与材质规则。
pub fn terrain_surfaces(model: &Model, origin: Origin) -> (SolidFaces, Mesh, Anchors) {
    let mut anchors = Anchors::default();
    let mut water = Mesh::default();
    let mut tags = Vec::new();
    let mut solid = Vec::new();
    visit_terrain_faces(
        model,
        origin,
        |face| {
            if face.block == exa_protocol::WATER {
                face.append_to(&mut water);
            } else {
                solid.push(face);
            }
        },
        |cell, block, neighbors, mask| {
            let tag = terrain_tag(neighbors, block);
            tags.resize(tags.len() + mask.count_ones() as usize, tag);
            if tag != u8::MAX {
                anchors.consider_faces(
                    model,
                    cell,
                    block,
                    neighbors,
                    mask,
                    tag & BESIDE_WATER != 0,
                );
            }
        },
    );
    debug_assert_eq!(solid.len(), tags.len());
    (SolidFaces { faces: solid, tags }, water, anchors)
}
