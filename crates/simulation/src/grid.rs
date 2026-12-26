mod coordinates;
mod section;
pub use crate::equipment_store::{EquipmentChange, EquipmentStore};
use exa_model::palette::CELLS;
use exa_model::{
    block::{valid_block, AIR, WATER},
    column_at, valid_column, valid_voxel, CHUNK_EDGE, WORLD_HEIGHT, WORLD_SIZE,
};
pub use section::PalettedSection;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Only resident sections consume memory. Missing sections are solid/unknown.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    // Checkpoints share sections until a write changes a cell.
    pub blocks: BTreeMap<[i32; 3], Arc<PalettedSection>>,
    pub equipment: EquipmentStore,
}
impl Grid {
    /// A known empty demo area, also useful for isolated simulations.
    pub fn empty() -> Self {
        Self {
            blocks: Self::origins()
                .map(|o| (o, Arc::new(PalettedSection::raw(vec![AIR; CELLS]))))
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
                let i = Self::local_index(p);
                if b[i] != block {
                    Arc::make_mut(b).set(i, block);
                }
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
        self.install_chunk(origin, Cow::Borrowed(blocks))
    }

    /// Reuse a decoded section's allocation after the same checks as borrowed terrain.
    pub fn apply_owned_chunk(&mut self, origin: [i32; 3], blocks: Vec<u8>) -> bool {
        self.install_chunk(origin, Cow::Owned(blocks))
    }

    fn install_chunk(&mut self, origin: [i32; 3], blocks: Cow<'_, [u8]>) -> bool {
        if blocks.len() != CELLS
            || blocks.iter().any(|b| !valid_block(*b))
            || !valid_voxel(origin)
            || origin.iter().any(|v| v.rem_euclid(CHUNK_EDGE) != 0)
        {
            return false;
        }
        let mut blocks = blocks.into_owned();
        // Do not pin a decoder's oversized buffer for the lifetime of the section.
        blocks.shrink_to_fit();
        self.blocks
            .insert(origin, Arc::new(PalettedSection::raw(blocks)));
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
    /// Sections covering the offline demo area.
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
        world.set([0, 0, 0], AIR);
        assert!(Arc::ptr_eq(
            &snapshot.blocks[&[0; 3]],
            &world.blocks[&[0; 3]]
        ));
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
    fn packed_edit_preserves_snapshots_and_compares_by_cells() {
        use exa_model::palette::SectionView;
        let mut world = Grid::unknown();
        let origin = [-16, 0, 0];
        let mut source = vec![AIR; CELLS];
        source[0] = WATER;
        source[2] = WATER;
        let packed = PalettedSection::raw(source.clone()).compact().unwrap();
        world.blocks.insert(origin, Arc::new(packed));
        let snapshot = world.clone();
        world.set(origin, WATER);
        assert!(Arc::ptr_eq(
            &snapshot.blocks[&origin],
            &world.blocks[&origin]
        ));
        for i in [0, 2] {
            world.set([origin[0] + i, 0, 0], AIR);
            source[i as usize] = AIR;
            let updated = &world.blocks[&origin];
            assert!(updated.is_compact());
            assert!(matches!(updated.view(), SectionView::Packed { .. }));
            let repacked = PalettedSection::raw(source.clone()).compact().unwrap();
            assert_eq!(updated.as_ref(), &repacked);
            assert_eq!(snapshot.get([origin[0] + i, 0, 0]), WATER);
        }
        world.set(origin, exa_model::block::STONE);
        source[0] = exa_model::block::STONE;
        assert_eq!(world.blocks[&origin].view(), SectionView::Raw(&source));
    }

    #[test]
    fn owned_sections_reuse_decoded_bytes_and_preserve_in_flight_snapshots() {
        let origin = [-16, WORLD_HEIGHT - CHUNK_EDGE, 0];
        let mut grid = Grid::unknown();
        let mut blocks = vec![AIR; CELLS];
        blocks[CELLS - 1] = WATER;
        let data = blocks.as_ptr();
        assert!(grid.apply_owned_chunk(origin, blocks));
        assert!(std::ptr::eq(data, &grid.blocks[&origin][0]));
        let snapshot = grid.clone();
        let corner = [-1, WORLD_HEIGHT - 1, CHUNK_EDGE - 1];
        grid.set(corner, AIR);
        assert_eq!(snapshot.get(corner), WATER);
        assert_eq!(grid.get(corner), AIR);
        assert!(grid.apply_owned_chunk(origin, vec![WATER; CELLS]));
        assert_eq!(grid.get(origin), WATER);
        assert_eq!(snapshot.get(origin), AIR);
    }

    #[test]
    fn invalid_borrowed_and_owned_sections_leave_the_resident_section_untouched() {
        let mut grid = Grid::unknown();
        let origin = [-16, 0, 16];
        assert!(grid.apply_chunk(origin, &[AIR; CELLS]));
        let resident = grid.blocks[&origin].clone();
        let mut invalid = vec![WATER; CELLS];
        invalid[CELLS - 1] = 255;
        for (key, blocks) in [
            (origin, invalid),
            (origin, vec![WATER; CELLS - 1]),
            (origin, vec![WATER; CELLS + 1]),
            ([-15, 0, 16], vec![WATER; CELLS]),
            ([-16, WORLD_HEIGHT, 16], vec![WATER; CELLS]),
            ([i32::MIN, 0, 16], vec![WATER; CELLS]),
        ] {
            assert!(!grid.apply_chunk(key, &blocks));
            assert!(!grid.apply_owned_chunk(key, blocks));
            assert_eq!(grid.blocks.len(), 1);
            assert!(Arc::ptr_eq(&grid.blocks[&origin], &resident));
        }
    }

    #[test]
    fn signed_sections_unload_and_reject_invalid_origins() {
        let mut g = Grid::unknown();
        assert!(g.solid([-1, 1, -17]));
        assert!(g.apply_chunk([-16, 0, -32], &vec![AIR; 4096]));
        g.set([-1, 1, -17], exa_model::block::STONE);
        assert_eq!(g.get([-1, 1, -17]), exa_model::block::STONE);
        assert_eq!(g.get([-16, 1, -32]), AIR);
        g.unload_column([-1, -2]);
        assert!(g.blocks.is_empty());
        assert!(!g.apply_chunk([i32::MAX, 0, 0], &vec![AIR; 4096]));
    }
}
