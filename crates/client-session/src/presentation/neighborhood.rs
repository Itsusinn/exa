//! The 27 shared sections used by one terrain mesh. Fine tiles never supply
//! known air, material IDs, or canopy samples.
use super::{occupied, Client3d, DistantTileKey, Equipment, FAR_SOLID, WORLD_HEIGHT};
use exa_client_state::distant::Tile;
use exa_simulation::grid::PalettedSection;
use std::sync::Arc;

type Point = [i32; 3];
const OFFSETS: [i32; 3] = [-16, 0, 16];

pub(super) fn keys([x, _, z]: Point) -> [[DistantTileKey; 3]; 3] {
    OFFSETS.map(|dx| {
        OFFSETS.map(|dz| DistantTileKey {
            origin: [x + dx, z + dz],
            stride: 1,
        })
    })
}

pub(super) fn devices(model: &Client3d, origin: Point) -> impl Iterator<Item = &Equipment> {
    let columns = keys(origin)
        .into_iter()
        .flatten()
        .map(|key| key.origin.map(|v| v.div_euclid(16)));
    model.terrain.equipment.in_columns(columns)
}

pub(super) fn positions([x, z]: [i32; 2], y: i32) -> [Point; 3] {
    OFFSETS.map(|dy| [x, y + dy, z])
}

pub(super) fn fine_tile(model: &Client3d, key: DistantTileKey) -> Option<&Tile> {
    if model.distant.desired.contains(&key) {
        model.distant.tiles.get(&key)
    } else {
        None
    }
}

struct Column {
    sections: [Option<Arc<PalettedSection>>; 3],
    fine: Option<Arc<[u8]>>,
}

pub(super) struct Neighborhood {
    pub origin: Point,
    columns: [[Column; 3]; 3],
}

impl Neighborhood {
    pub fn capture(model: &Client3d, origin: Point) -> Self {
        let columns = keys(origin).map(|row| {
            row.map(|key| {
                let positions = positions(key.origin, origin[1]);
                let sections = positions.map(|p| model.terrain.blocks.get(&p).cloned());
                let missing = sections
                    .iter()
                    .zip(positions)
                    .any(|(section, p)| section.is_none() && (0..WORLD_HEIGHT).contains(&p[1]));
                let fine = if missing {
                    fine_tile(model, key).map(|tile| tile.blocks.clone())
                } else {
                    None
                };
                Column { sections, fine }
            })
        });
        Self { origin, columns }
    }

    pub fn center(&self) -> Option<&Arc<PalettedSection>> {
        self.columns[1][1].sections[1].as_ref()
    }

    // A vertical canopy probe starts in the center and rises at most nine cells.
    pub fn canopy_block(&self, [x, y, z]: Point) -> u8 {
        let [ox, oy, oz] = self.origin;
        let [x, y, z] = [x - ox, y - oy, z - oz].map(|v| v as usize);
        self.columns[1][1].sections[1 + y / 16]
            .as_ref()
            .map_or(255, |section| section[x + 16 * (z + 16 * (y % 16))])
    }

    // A sealed section needs no AO halo. Only the six touching planes matter.
    pub fn sealed(&self) -> bool {
        for ([x, y, z], offset, row, col) in [
            ([0, 1, 1], 15, 256, 16),
            ([2, 1, 1], 0, 256, 16),
            ([1, 0, 1], 3840, 16, 1),
            ([1, 2, 1], 0, 16, 1),
            ([1, 1, 0], 240, 256, 1),
            ([1, 1, 2], 0, 256, 1),
        ] {
            if y == 0 && self.origin[1] == 0 {
                continue;
            }
            let Some(section) = &self.columns[x][z].sections[y] else {
                return false;
            };
            for r in 0..16 {
                for c in 0..16 {
                    if !occupied(section[offset + r * row + c * col]) {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub fn fill_halo(&self, bytes: &[u8], halo: &mut [u8]) {
        // Copy contiguous center rows and just the touching slice of each neighbor.
        let spans = [(0usize..1, 15usize), (1..17, 0), (17..18, 0)];
        for (iy, (ys, sy)) in spans.iter().enumerate() {
            let y = self.origin[1] + OFFSETS[iy];
            if !(0..WORLD_HEIGHT).contains(&y) {
                continue;
            }
            for (iz, (zs, sz)) in spans.iter().enumerate() {
                for (ix, (xs, sx)) in spans.iter().enumerate() {
                    let column = &self.columns[ix][iz];
                    let near = &column.sections[iy];
                    if near.is_none() && column.fine.is_none() {
                        continue;
                    }
                    for (dy, hy) in ys.clone().enumerate() {
                        for (dz, hz) in zs.clone().enumerate() {
                            let dst = xs.start + 18 * (hz + 18 * hy);
                            let src = sx + 16 * (sz + dz + 16 * (sy + dy));
                            if [ix, iy, iz] == [1; 3] {
                                halo[dst..dst + 16].copy_from_slice(&bytes[src..src + 16]);
                            } else if let Some(section) = near {
                                for i in 0..xs.len() {
                                    halo[dst + i] = section[src + i];
                                }
                            } else if let Some(tile) = &column.fine {
                                for i in 0..xs.len() {
                                    if occupied(tile[256 * y as usize + src + i]) {
                                        halo[dst + i] = FAR_SOLID;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
