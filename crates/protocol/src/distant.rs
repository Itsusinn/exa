use crate::{valid_column, CHUNK_EDGE};
use std::collections::BTreeSet;

pub const FAR_DISTANCE: i32 = 2048;
pub const MAX_WANTED_TILES: usize = 1024;
pub const MAX_CACHED_TILES: usize = 1536;
pub const MAX_DISTANT_CACHE_BYTES: usize = 48 * 1024 * 1024;

mod layout;
pub use layout::*;

impl DistantTileKey {
    pub const ROOT_STRIDE: u8 = 32;
    pub const STRIDES: [u8; 6] = [1, 2, 4, 8, 16, Self::ROOT_STRIDE];
    const ROOT_SPAN: i32 = CHUNK_EDGE * Self::ROOT_STRIDE as i32;

    /// The same root owns the raw tile and all of its displayed versions.
    pub fn root(self) -> Self {
        Self {
            origin: self
                .origin
                .map(|v| v.div_euclid(Self::ROOT_SPAN) * Self::ROOT_SPAN),
            stride: Self::ROOT_STRIDE,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DistantPlan {
    pub roots: Vec<DistantTileKey>,
    /// Includes ancestors as fallback coverage, not only the finest leaves.
    pub nodes: Vec<DistantTileKey>,
    pub leaves: BTreeSet<DistantTileKey>,
}

pub fn distant_plan(center: [i32; 2]) -> DistantPlan {
    if !valid_column(center) {
        return DistantPlan::default();
    }
    let world = center.map(|v| v * CHUNK_EDGE + CHUNK_EDGE / 2);
    let span = DistantTileKey::ROOT_SPAN;
    let root = world.map(|v| v.div_euclid(span));
    let mut plan = DistantPlan::default();
    let root_radius = FAR_DISTANCE / span;
    for z in -root_radius..=root_radius {
        for x in -root_radius..=root_radius {
            let key = DistantTileKey {
                origin: [(root[0] + x) * span, (root[1] + z) * span],
                stride: DistantTileKey::ROOT_STRIDE,
            };
            if distant_tile_block_count(key).is_some() {
                plan.roots.push(key);
            }
        }
    }
    for i in 0..plan.roots.len() {
        visit(plan.roots[i], center, world, &mut plan);
    }
    debug_assert!(plan.nodes.len() <= MAX_WANTED_TILES);
    plan
}

fn visit(key: DistantTileKey, center: [i32; 2], world: [i32; 2], plan: &mut DistantPlan) {
    plan.nodes.push(key);
    let distance = (0..2)
        .map(|i| {
            (key.origin[i] - world[i])
                .max(world[i] - (key.origin[i] + key.span()))
                .max(0)
        })
        .max()
        .unwrap();
    if let Some(children) = key.refine(center, distance) {
        for child in children {
            visit(child, center, world, plan);
        }
    } else {
        plan.leaves.insert(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ServerMessage, AIR, WORLD_LIMIT};

    #[test]
    fn tile_layout_and_protocol_roundtrip() {
        for (stride, size) in [
            (1, 32768),
            (2, 16384),
            (4, 8192),
            (8, 8192),
            (16, 8192),
            (32, 8192),
        ] {
            let key = DistantTileKey {
                origin: [-512, 0],
                stride,
            };
            let blocks = vec![AIR; size];
            assert!(valid_distant_tile(key, &blocks));
            let message = ServerMessage::DistantTile {
                epoch: 7,
                key,
                revision: 3,
                blocks,
            };
            assert_eq!(
                rmp_serde::from_slice::<ServerMessage>(&rmp_serde::to_vec(&message).unwrap())
                    .unwrap(),
                message
            );
        }
        assert!(distant_tile_block_count(DistantTileKey {
            origin: [1, 0],
            stride: 2
        })
        .is_none());
        assert!(distant_tile_block_count(DistantTileKey {
            origin: [0, 0],
            stride: 0
        })
        .is_none());
        assert!(distant_tile_block_count(DistantTileKey {
            origin: [WORLD_LIMIT, 0],
            stride: 32
        })
        .is_none());
    }

    /* Exercise the native boundary of the verified transition.
     * Origin Rust: <none; new executable code>
     */
    #[test]
    fn children_match_original_order_and_partition_edge_columns() {
        for stride in 0..=u8::MAX {
            let span = i32::from(stride) * 16;
            for x in [i32::MIN, -32768, -512, -1, 0, 32768 - span, 32768, i32::MAX] {
                let key = DistantTileKey {
                    origin: [x, -512],
                    stride,
                };
                let valid = matches!(stride, 1 | 2 | 4 | 8 | 16 | 32)
                    && x.rem_euclid(span) == 0
                    && x >= -32768
                    && x <= 32768 - span;
                assert_eq!(distant_tile_block_count(key).is_some(), valid);
                assert!(!key.contains_column([i32::MAX, i32::MIN]));
                let kids = key.children();
                assert_eq!(kids.is_some(), valid && stride > 1);
                let Some(kids) = kids else {
                    continue;
                };
                assert_eq!(
                    kids,
                    std::array::from_fn(|i| DistantTileKey {
                        origin: [
                            x + (i as i32 % 2) * (span / 2),
                            -512 + (i as i32 / 2) * (span / 2)
                        ],
                        stride: stride / 2,
                    })
                );
                for dx in -1..=i32::from(stride) {
                    for dz in -1..=i32::from(stride) {
                        let col = [x / 16 + dx, -32 + dz];
                        let inside = (0..i32::from(stride)).contains(&dx)
                            && (0..i32::from(stride)).contains(&dz);
                        assert_eq!(key.contains_column(col), inside);
                        assert_eq!(
                            kids.iter().filter(|k| k.contains_column(col)).count(),
                            usize::from(inside)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn plan_bound_guard_negative_seams_and_world_edges() {
        for x in -32..32 {
            for z in -32..32 {
                let center = [x, z];
                let plan = distant_plan(center);
                assert_eq!(plan.roots.len(), 81);
                assert!(plan.nodes.len() <= 801);
                assert_eq!(
                    plan.nodes.iter().copied().collect::<BTreeSet<_>>().len(),
                    plan.nodes.len()
                );
                for dz in -4..=4 {
                    for dx in -4..=4 {
                        assert!(plan.leaves.contains(&DistantTileKey {
                            origin: [(x + dx) * 16, (z + dz) * 16],
                            stride: 1
                        }));
                    }
                }
            }
        }
        for center in [[-2048, -2048], [2047, 2047], [-2048, 2047]] {
            let plan = distant_plan(center);
            assert!(!plan.roots.is_empty());
            assert!(plan
                .nodes
                .iter()
                .all(|&k| distant_tile_block_count(k).is_some()));
        }
        assert!(distant_plan([i32::MAX, 0]).nodes.is_empty());
    }
}
