//! CPU meshes and vegetation for near sections. Call [Near::take_dirty] after each session update,
//! drain [Near::take] within the upload budget, then refill the queue with [Near::schedule].
//! Hand off empty sections too. Keep terrain on anchor updates and remove whole sections on unload.
//! The host confirms near and far coverage and GPU uploads only after accepting the data.
use super::{visit_terrain_faces, TerrainFace};
use crate::{mesh::Mesh, session::Model};

mod scheduler;
mod vegetation;
pub use scheduler::{Near, Output};
pub use vegetation::Anchors;

#[cfg(test)]
mod tests;

type Origin = [i32; 3];

/// Unexpanded solid faces and one tag per face at the same index. Water surfaces are stored separately.
#[derive(Default)]
pub struct SolidFaces {
    pub faces: Vec<TerrainFace>,
    pub tags: Vec<u8>,
}

/// The low five bits identify the block. The remaining bits mark adjacent water, grass above and adjacent mossy stone.
/// Use 255 for untagged surfaces such as water and furniture.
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

/// Sample resident sections synchronously in the same face order and with the same materials as background work.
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
