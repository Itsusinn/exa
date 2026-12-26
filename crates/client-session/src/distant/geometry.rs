//! CPU-only reduction and greedy meshing of one native volume tile.
use super::{MAX_COARSE_VERTICES, MAX_FINE_VERTICES};
use crate::mesh::{TerrainMesh, NORMALS};
use exa_protocol::{DistantTileKey, AIR, WATER, WORLD_HEIGHT};
use std::borrow::Cow;

struct Cells<'a> {
    dimensions: [usize; 3],
    step: [usize; 3],
    blocks: Cow<'a, [u8]>,
}

impl<'a> Cells<'a> {
    fn from_tile(tile: DistantTileKey, source: &'a [u8], factor: usize) -> Self {
        let edge = 16 / factor;
        let y_stride = usize::from(tile.y_stride());
        let height = WORLD_HEIGHT as usize / y_stride;
        let horizontal = usize::from(tile.stride) * factor;
        let blocks = if factor == 1 {
            assert_eq!(source.len(), edge * edge * height);
            Cow::Borrowed(source)
        } else {
            let mut blocks = vec![AIR; edge * edge * height];
            for y in 0..height {
                for z in 0..edge {
                    for x in 0..edge {
                        let mut counts = [0u16; 256];
                        for dz in 0..factor {
                            for dx in 0..factor {
                                let i = x * factor + dx + 16 * (z * factor + dz + 16 * y);
                                counts[source[i] as usize] += 1;
                            }
                        }
                        // Exhaustively reduce the native tile cells. No heightmap,
                        // sparse sampling or invented empty source cells.
                        let block = (1..255)
                            .filter(|&b| b != WATER as usize && counts[b] > 0)
                            .max_by_key(|&b| (counts[b], std::cmp::Reverse(b)))
                            .map_or(
                                if counts[WATER as usize] > 0 {
                                    WATER
                                } else {
                                    AIR
                                },
                                |b| b as u8,
                            );
                        blocks[x + edge * (z + edge * y)] = block;
                    }
                }
            }
            Cow::Owned(blocks)
        };
        Self {
            dimensions: [edge, height, edge],
            step: [horizontal, y_stride, horizontal],
            blocks,
        }
    }

    fn get(&self, p: [i32; 3]) -> u8 {
        if (0..3).any(|a| p[a] < 0 || p[a] >= self.dimensions[a] as i32) {
            return AIR;
        }
        let [x, y, z] = p.map(|v| v as usize);
        self.blocks[x + self.dimensions[0] * (z + self.dimensions[2] * y)]
    }
}

pub(super) fn generate(
    tile: DistantTileKey,
    source: &[u8],
    cancelled: impl Fn() -> bool,
) -> Option<(u16, TerrainMesh)> {
    let budget = if tile.stride == 1 {
        MAX_FINE_VERTICES
    } else {
        MAX_COARSE_VERTICES
    };
    let mut factor = 1;
    loop {
        if cancelled() {
            return None;
        }
        let cells = Cells::from_tile(tile, source, factor);
        match mesh(tile.origin, &cells, budget, &cancelled) {
            Build::Ready(mesh) => return Some((u16::from(tile.stride) * factor as u16, mesh)),
            Build::Cancelled => return None,
            Build::OverBudget => {
                // A fully reduced X/Z tile has one cell per native Y layer.
                // Even 64 isolated layers fit the coarse budget; Y never exceeds 4 m.
                assert!(
                    factor < 16,
                    "closed native tile must fit its hard vertex budget"
                );
                factor *= 2;
            }
        }
    }
}

enum Build {
    Ready(TerrainMesh),
    OverBudget,
    Cancelled,
}

fn mesh(
    origin: [i32; 2],
    cells: &Cells<'_>,
    budget: usize,
    cancelled: &impl Fn() -> bool,
) -> Build {
    let mut result = TerrainMesh::default();
    let dimensions = cells.dimensions;
    let base = [origin[0], 0, origin[1]];
    // Closed boundaries are deliberate: a neighboring tile or parent may not
    // have reached the GPU yet. All visible selections must be disjoint volumes.
    // Opposing internal boundary faces lie inside occupied volumes, not skirts.
    for (face, normal) in NORMALS.iter().enumerate() {
        let axis = face / 2;
        let axes = match axis {
            0 => [1, 2],
            1 => [0, 2],
            _ => [0, 1],
        };
        let width = dimensions[axes[0]];
        let height = dimensions[axes[1]];
        let mut mask = vec![AIR; width * height];
        for plane in 0..dimensions[axis] {
            if cancelled() {
                return Build::Cancelled;
            }
            mask.fill(AIR);
            for v in 0..height {
                for u in 0..width {
                    let mut p = [0i32; 3];
                    p[axis] = plane as i32;
                    p[axes[0]] = u as i32;
                    p[axes[1]] = v as i32;
                    let block = cells.get(p);
                    if block == AIR {
                        continue;
                    }
                    let q = std::array::from_fn(|a| p[a] + normal[a] as i32);
                    let neighbor = cells.get(q);
                    if neighbor == AIR || (neighbor == WATER && block != WATER) {
                        mask[u + width * v] = block;
                    }
                }
            }
            for v in 0..height {
                let mut u = 0;
                while u < width {
                    let block = mask[u + width * v];
                    if block == AIR {
                        u += 1;
                        continue;
                    }
                    let mut w = 1;
                    while u + w < width && mask[u + w + width * v] == block {
                        w += 1;
                    }
                    let mut h = 1;
                    while v + h < height && (u..u + w).all(|x| mask[x + width * (v + h)] == block) {
                        h += 1;
                    }
                    if result.vertex_count() + 6 > budget {
                        return Build::OverBudget;
                    }
                    let mut min = base.map(|v| v as f32);
                    min[axis] += (plane * cells.step[axis]) as f32;
                    min[axes[0]] += (u * cells.step[axes[0]]) as f32;
                    min[axes[1]] += (v * cells.step[axes[1]]) as f32;
                    let mut size = cells.step.map(|v| v as f32);
                    size[axes[0]] *= w as f32;
                    size[axes[1]] *= h as f32;
                    let (color, pattern) = crate::presentation::terrain_finish(block, face);
                    let surface = if block == WATER {
                        &mut result.water
                    } else {
                        &mut result.solid
                    };
                    surface.block_face(min, size, face, color, pattern);
                    for row in v..v + h {
                        mask[u + width * row..u + w + width * row].fill(AIR);
                    }
                    u += w;
                }
            }
        }
    }
    Build::Ready(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::{distant_tile_block_count, PLANK, STONE};

    #[test]
    fn native_volume_mesh_preserves_floating_slabs_and_signed_world_alignment() {
        for stride in [1, 2, 4, 8, 16, 32] {
            let tile = DistantTileKey {
                origin: [-512, -1024],
                stride,
            };
            let mut blocks = vec![AIR; distant_tile_block_count(tile).unwrap()];
            for z in 0..16 {
                for x in 0..16 {
                    blocks[x + 16 * (z + 16 * 3)] = PLANK;
                }
            }
            let cells = Cells::from_tile(tile, &blocks, 1);
            assert_eq!(
                cells.dimensions,
                [16, WORLD_HEIGHT as usize / tile.y_stride() as usize, 16]
            );
            assert!(
                cells.blocks.len() <= 32768,
                "never expand a 512 m tile into metre cells"
            );
            let (stride_used, mesh) = generate(tile, &blocks, || false).unwrap();
            assert_eq!(stride_used, u16::from(stride));
            assert_eq!(mesh.vertex_count(), 36);
            assert!(mesh.solid.vertices.iter().all(|v| (tile.origin[0] as f32
                ..=(tile.origin[0] + tile.span()) as f32)
                .contains(&v.position[0])
                && (tile.origin[1] as f32..=(tile.origin[1] + tile.span()) as f32)
                    .contains(&v.position[2])
                && (3.0 * tile.y_stride() as f32..=4.0 * tile.y_stride() as f32)
                    .contains(&v.position[1])));
        }
    }

    #[test]
    fn native_cells_borrow_the_payload_and_reduction_leaves_it_unchanged() {
        let tile = DistantTileKey {
            origin: [-16, 0],
            stride: 1,
        };
        let mut source = vec![AIR; distant_tile_block_count(tile).unwrap()];
        source[1] = STONE;
        source[16] = WATER;
        let native = Cells::from_tile(tile, &source, 1);
        assert!(std::ptr::eq(native.blocks.as_ref(), source.as_slice()));
        let reduced = Cells::from_tile(tile, &source, 2);
        assert_eq!(reduced.get([0, 0, 0]), STONE);
        assert_eq!(native.get([0, 0, 0]), AIR);
        assert_eq!(native.get([1, 0, 0]), STONE);
        assert_eq!(native.get([0, 0, 1]), WATER);
    }

    #[test]
    fn adjacent_water_and_stone_share_one_budget() {
        let mut blocks = vec![AIR; 32768];
        blocks[0] = WATER;
        blocks[1] = STONE;
        let tile = DistantTileKey {
            origin: [0, 0],
            stride: 1,
        };
        let cells = Cells::from_tile(tile, &blocks, 1);
        assert!(matches!(
            mesh(tile.origin, &cells, 65, &|| false),
            Build::OverBudget
        ));
        let Build::Ready(result) = mesh(tile.origin, &cells, 66, &|| false) else {
            panic!()
        };
        assert_eq!(result.solid.vertices.len(), 36);
        assert_eq!(result.water.vertices.len(), 30);
        assert!(result.water.vertices.iter().all(|v| v.position[0] <= 1.));
        assert!(result.solid.vertices.iter().all(|v| v.position[0] >= 1.));
    }

    #[test]
    fn mixed_resolution_tiles_keep_closed_shared_boundaries() {
        let mut fine = vec![AIR; 32768];
        fine[15 + 16 * (4 + 16 * 6)] = STONE;
        let fine_key = DistantTileKey {
            origin: [-16, 0],
            stride: 1,
        };
        let (_, fine) = generate(fine_key, &fine, || false).unwrap();
        let coarse_key = DistantTileKey {
            origin: [0, 0],
            stride: 2,
        };
        let mut coarse = vec![AIR; distant_tile_block_count(coarse_key).unwrap()];
        coarse[16 * (2 + 16 * 3)] = STONE;
        let (_, coarse) = generate(coarse_key, &coarse, || false).unwrap();
        assert_eq!(fine.vertex_count(), 36);
        assert_eq!(coarse.vertex_count(), 36);
        assert!(fine
            .solid
            .vertices
            .iter()
            .filter(|v| v.normal == [1.0, 0.0, 0.0])
            .all(|v| v.position[0] == 0.0));
        assert!(coarse
            .solid
            .vertices
            .iter()
            .filter(|v| v.normal == [-1.0, 0.0, 0.0])
            .all(|v| v.position[0] == 0.0));
    }

    #[test]
    fn checkerboards_degrade_with_bounded_vertices_without_coarsening_y() {
        for stride in [1, 2, 32] {
            let tile = DistantTileKey {
                origin: [0, 0],
                stride,
            };
            let mut blocks = vec![AIR; distant_tile_block_count(tile).unwrap()];
            for y in 0..WORLD_HEIGHT as usize / tile.y_stride() as usize {
                for z in 0..16 {
                    for x in 0..16 {
                        if (x + y + z) % 2 == 0 {
                            blocks[x + 16 * (z + 16 * y)] = PLANK;
                        }
                    }
                }
            }
            let (stride_used, mesh) = generate(tile, &blocks, || false).unwrap();
            assert!(stride_used > u16::from(stride));
            assert!(mesh.vertex_count() > 0);
            assert!(
                mesh.vertex_count()
                    <= if stride == 1 {
                        MAX_FINE_VERTICES
                    } else {
                        MAX_COARSE_VERTICES
                    }
            );
            assert_eq!(
                Cells::from_tile(tile, &blocks, 16).step[1],
                tile.y_stride() as usize
            );
        }
    }

    #[test]
    fn cancellation_during_a_plane_scan_returns_no_partial_mesh() {
        let tile = DistantTileKey {
            origin: [0, 0],
            stride: 1,
        };
        let checks = std::cell::Cell::new(0);
        let result = generate(tile, &vec![STONE; 32768], || {
            checks.set(checks.get() + 1);
            checks.get() == 3
        });
        assert!(result.is_none());
        assert_eq!(checks.get(), 3);
    }
}
