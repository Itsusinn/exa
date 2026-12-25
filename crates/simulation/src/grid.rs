mod coordinates;
mod section;
pub use crate::equipment_store::EquipmentStore;
use crate::palette::CELLS;
use exa_model::{
    block::{valid_block, AIR, WATER},
    column_at, valid_column, valid_voxel, CHUNK_EDGE, WORLD_HEIGHT, WORLD_SIZE,
};
pub use section::Section;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Only resident sections consume memory. Missing sections are solid/unknown.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    // In-flight checkpoints share immutable sections. An edit copies only
    // the touched 4 KiB section when a snapshot still owns it.
    pub blocks: BTreeMap<[i32; 3], Arc<Section>>,
    pub equipment: EquipmentStore,
}
impl Grid {
    /// A known empty legacy spawn area, also useful for isolated simulations.
    pub fn empty() -> Self {
        Self {
            blocks: Self::origins()
                .map(|o| (o, Arc::new(Section::raw(vec![AIR; CELLS]))))
                .collect(),
            equipment: EquipmentStore::default(),
        }
    }
    pub fn unknown() -> Self {
        Self {
            blocks: BTreeMap::new(),
            equipment: EquipmentStore::default(),
        }
    }
    /// Index into the legacy dense save layout, not the streaming world bounds.
    pub fn index(p: [i32; 3]) -> Option<usize> {
        if p.iter().zip(WORLD_SIZE).any(|(&v, n)| v < 0 || v >= n) {
            return None;
        }
        Some((p[0] + WORLD_SIZE[0] * (p[2] + WORLD_SIZE[2] * p[1])) as usize)
    }
    pub fn origin(p: [i32; 3]) -> [i32; 3] {
        /* Use the checked section origin.
         * Origin Rust: p.map(|v| v.div_euclid(CHUNK_EDGE) * CHUNK_EDGE)
         */
        coordinates::origin(p)
    }
    fn local_index(p: [i32; 3]) -> usize {
        /* Use the same decomposition to address a cell.
         * Origin Rust: let [x, y, z] = p.map(|v| v.rem_euclid(CHUNK_EDGE) as usize);
         *         x + 16 * (z + 16 * y)
         */
        coordinates::local_index(p)
    }
    pub fn get(&self, p: [i32; 3]) -> u8 {
        if !valid_voxel(p) {
            return 255;
        }
        self.blocks
            .get(&Self::origin(p))
            .map_or(255, |b| b[Self::local_index(p)])
    }
    pub fn set(&mut self, p: [i32; 3], block: u8) {
        if valid_voxel(p) {
            if let Some(b) = self.blocks.get_mut(&Self::origin(p)) {
                /* Use the verified one-cell writer after isolating the snapshot.
                 * Origin Rust: Arc::make_mut(b).make_raw()[Self::local_index(p)] = block;
                 */
                Arc::make_mut(b).set(Self::local_index(p), block);
            }
        }
    }
    pub fn solid(&self, p: [i32; 3]) -> bool {
        !matches!(self.get(p), AIR | WATER)
    }
    pub fn chunk(&self, origin: [i32; 3]) -> Vec<u8> {
        self.blocks
            .get(&origin)
            .map(|section| section.unpack())
            .unwrap_or_else(|| vec![255; CELLS])
    }
    pub fn apply_chunk(&mut self, origin: [i32; 3], blocks: &[u8]) -> bool {
        if blocks.len() != CELLS
            || blocks.iter().any(|b| !valid_block(*b))
            || !valid_voxel(origin)
            || origin.iter().any(|v| v.rem_euclid(CHUNK_EDGE) != 0)
        {
            return false;
        }
        self.blocks
            .insert(origin, Arc::new(Section::raw(blocks.to_vec())));
        true
    }
    pub fn has_column(&self, c: [i32; 2]) -> bool {
        (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize).all(|y| {
            self.blocks
                .contains_key(&[c[0] * CHUNK_EDGE, y, c[1] * CHUNK_EDGE])
        })
    }
    pub fn unload_column(&mut self, c: [i32; 2]) {
        for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
            self.blocks
                .remove(&[c[0] * CHUNK_EDGE, y, c[1] * CHUNK_EDGE]);
        }
    }
    pub fn columns(&self) -> BTreeSet<[i32; 2]> {
        self.blocks
            .keys()
            .map(|p| [p[0] / CHUNK_EDGE, p[2] / CHUNK_EDGE])
            .collect()
    }
    pub fn nearby_known(&self, p: [f32; 3]) -> bool {
        let c = column_at(p);
        (-1..=1).all(|z| {
            (-1..=1).all(|x| {
                let c = [c[0] + x, c[1] + z];
                !valid_column(c) || self.has_column(c)
            })
        })
    }
    pub fn legacy_blocks(&self) -> Vec<u8> {
        (0..WORLD_SIZE[1])
            .flat_map(|y| {
                (0..WORLD_SIZE[2])
                    .flat_map(move |z| (0..WORLD_SIZE[0]).map(move |x| self.get([x, y, z])))
            })
            .collect()
    }
    pub fn from_legacy(blocks: &[u8]) -> Self {
        let mut grid = Self::empty();
        for y in 0..WORLD_SIZE[1] {
            for z in 0..WORLD_SIZE[2] {
                for x in 0..WORLD_SIZE[0] {
                    grid.set([x, y, z], blocks[Self::index([x, y, z]).unwrap()]);
                }
            }
        }
        grid
    }
    /// Original spawn area's sections (offline demo and old save migration).
    pub fn origins() -> impl Iterator<Item = [i32; 3]> {
        (0..WORLD_HEIGHT)
            .step_by(CHUNK_EDGE as usize)
            .flat_map(|y| {
                (0..WORLD_SIZE[2])
                    .step_by(CHUNK_EDGE as usize)
                    .flat_map(move |z| {
                        (0..WORLD_SIZE[0])
                            .step_by(CHUNK_EDGE as usize)
                            .map(move |x| [x, y, z])
                    })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /* Exercise the native boundary of the verified transition.
     * Origin Rust: <none; new executable code>
     */
    #[test]
    fn signed_extremes_match_euclidean_layout_and_visit_each_cell_once() {
        for base in [i32::MIN, -32768, -16, 0, 32752, i32::MAX - 15] {
            let mut seen = [false; 4096];
            for x in 0..16 {
                for y in 0..16 {
                    for z in 0..16 {
                        let p = [base + x, -16 + y, (i32::MAX - 15) + z];
                        assert_eq!(Grid::origin(p), p.map(|v| v.div_euclid(16) * 16));
                        let [a, b, c] = p.map(|v| v.rem_euclid(16) as usize);
                        let i = Grid::local_index(p);
                        assert_eq!(i, a + 16 * c + 256 * b);
                        assert!(!std::mem::replace(&mut seen[i], true));
                    }
                }
            }
            assert!(seen.into_iter().all(|set| set));
        }
    }

    #[test]
    fn snapshot_preserves_edits_and_shares_untouched_sections() {
        let mut world = Grid::empty();
        let snapshot = world.clone();
        world.set([0, 0, 0], exa_model::block::STONE);
        assert_eq!(snapshot.get([0, 0, 0]), AIR);
        assert_eq!(world.get([0, 0, 0]), exa_model::block::STONE);
        let untouched = [0, 16, 0];
        assert!(Arc::ptr_eq(
            &snapshot.blocks[&untouched],
            &world.blocks[&untouched]
        ));
        world.unload_column([0, 0]);
        assert!(snapshot.has_column([0, 0]));
    }

    #[test]
    fn signed_sections_unload_and_legacy_layout() {
        let mut g = Grid::unknown();
        assert!(g.solid([-1, 1, -17]));
        assert!(g.apply_chunk([-16, 0, -32], &vec![AIR; 4096]));
        g.set([-1, 1, -17], exa_model::block::STONE);
        assert_eq!(g.get([-1, 1, -17]), exa_model::block::STONE);
        assert_eq!(g.get([-16, 1, -32]), AIR);
        g.unload_column([-1, -2]);
        assert!(g.blocks.is_empty());
        assert!(!g.apply_chunk([i32::MAX, 0, 0], &vec![AIR; 4096]));
        let mut g = Grid::empty();
        g.set([17, 25, 49], exa_model::block::CHEST);
        assert_eq!(Grid::from_legacy(&g.legacy_blocks()), g);
    }
}
