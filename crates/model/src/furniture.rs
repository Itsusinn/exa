//! Single-cell solids shared by movement, ray queries and mesh generation.
//! Local XYZ starts at the cell minimum, with Y up. The front is the foot of
//! the bed, the open side of the chair, or the accessible face of storage.
//! The table is symmetric. All parts, including fittings, are solid.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FurnitureKind {
    Bed,
    Table,
    Chair,
    Cabinet,
    Shelf,
    MedicalCabinet,
    Toolbox,
}

/// The unrotated template faces +Z. Each structure quarter turn maps
/// (x, z) to (-z, x) about the cell centre, including for negative cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FurnitureFacing {
    PosZ,
    NegX,
    NegZ,
    PosX,
}

impl FurnitureFacing {
    pub const ALL: [Self; 4] = [Self::PosZ, Self::NegX, Self::NegZ, Self::PosX];

    pub const fn rotated(self, quarter_turns: u8) -> Self {
        Self::ALL[(self as usize + quarter_turns as usize) % 4]
    }

    pub const fn front_normal(self) -> [i32; 3] {
        match self {
            Self::PosZ => [0, 0, 1],
            Self::NegX => [-1, 0, 0],
            Self::NegZ => [0, 0, -1],
            Self::PosX => [1, 0, 0],
        }
    }
}

/// Surface groups only. The client chooses textures and colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FurnitureMaterial {
    Wood,
    Bedding,
    Pillow,
    Steel,
    Enamel,
    MedicalMark,
    PaintedMetal,
    Gravel,
}

/// Axis-aligned bounds in cell units. Parts may share faces but never volume.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FurnitureBox {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub material: FurnitureMaterial,
}

impl FurnitureBox {
    /// Translate once, using a world cell for physics or a chunk-local cell for meshes.
    pub fn bounds_at(self, cell: [i32; 3]) -> ([f32; 3], [f32; 3]) {
        let offset = |p: [f32; 3]| std::array::from_fn(|i| cell[i] as f32 + p[i]);
        (offset(self.min), offset(self.max))
    }

    const fn quarter_turn(self) -> Self {
        Self {
            min: [1.0 - self.max[2], self.min[1], self.min[0]],
            max: [1.0 - self.min[2], self.max[1], self.max[0]],
            material: self.material,
        }
    }
}

impl FurnitureKind {
    pub const ALL: [Self; 7] = [
        Self::Bed,
        Self::Table,
        Self::Chair,
        Self::Cabinet,
        Self::Shelf,
        Self::MedicalCabinet,
        Self::Toolbox,
    ];

    /// Storage belongs to the cell, never to an individual part or shelf level.
    pub const fn is_storage(self) -> bool {
        match self {
            Self::Bed | Self::Table | Self::Chair => false,
            Self::Cabinet | Self::Shelf | Self::MedicalCabinet | Self::Toolbox => true,
        }
    }

    /// Stable part order across all orientations. No allocation or runtime rotation.
    pub fn boxes(self, facing: FurnitureFacing) -> &'static [FurnitureBox] {
        let i = facing as usize;
        match self {
            Self::Bed => &BED[i],
            Self::Table => &TABLE[i],
            Self::Chair => &CHAIR[i],
            Self::Cabinet => &CABINET[i],
            Self::Shelf => &SHELF[i],
            Self::MedicalCabinet => &MEDICAL_CABINET[i],
            Self::Toolbox => &TOOLBOX[i],
        }
    }
}

// Sixteenths and their complements are exact in f32 throughout exa's world.
const fn part(material: FurnitureMaterial, min: [u8; 3], max: [u8; 3]) -> FurnitureBox {
    const fn units([x, y, z]: [u8; 3]) -> [f32; 3] {
        [x as f32 / 16.0, y as f32 / 16.0, z as f32 / 16.0]
    }
    FurnitureBox {
        min: units(min),
        max: units(max),
        material,
    }
}

const fn orientations<const N: usize>(parts: [FurnitureBox; N]) -> [[FurnitureBox; N]; 4] {
    let mut result = [parts; 4];
    let mut turn = 1;
    while turn < 4 {
        let mut i = 0;
        while i < N {
            result[turn][i] = result[turn - 1][i].quarter_turn();
            i += 1;
        }
        turn += 1;
    }
    result
}

use FurnitureMaterial::*;

static BED: [[FurnitureBox; 5]; 4] = orientations([
    part(Wood, [2, 0, 0], [14, 10, 2]),
    part(Wood, [2, 0, 14], [14, 3, 16]),
    part(Wood, [2, 3, 2], [14, 5, 16]),
    part(Bedding, [2, 5, 2], [14, 8, 16]),
    part(Pillow, [4, 8, 3], [12, 10, 7]),
]);

static TABLE: [[FurnitureBox; 5]; 4] = orientations([
    part(Wood, [0, 11, 0], [16, 13, 16]),
    part(Wood, [1, 0, 1], [3, 11, 3]),
    part(Wood, [13, 0, 1], [15, 11, 3]),
    part(Wood, [1, 0, 13], [3, 11, 15]),
    part(Wood, [13, 0, 13], [15, 11, 15]),
]);

static CHAIR: [[FurnitureBox; 6]; 4] = orientations([
    part(Wood, [3, 6, 3], [13, 8, 13]),
    part(Wood, [3, 8, 3], [13, 16, 5]),
    part(Wood, [3, 0, 3], [5, 6, 5]),
    part(Wood, [11, 0, 3], [13, 6, 5]),
    part(Wood, [3, 0, 11], [5, 6, 13]),
    part(Wood, [11, 0, 11], [13, 6, 13]),
]);

static CABINET: [[FurnitureBox; 5]; 4] = orientations([
    part(Wood, [0, 0, 1], [16, 15, 10]),
    part(Wood, [0, 1, 10], [7, 14, 11]),
    part(Wood, [9, 1, 10], [16, 14, 11]),
    part(Steel, [5, 6, 11], [6, 10, 12]),
    part(Steel, [10, 6, 11], [11, 10, 12]),
]);

static SHELF: [[FurnitureBox; 6]; 4] = orientations([
    part(Steel, [0, 0, 0], [1, 16, 8]),
    part(Steel, [15, 0, 0], [16, 16, 8]),
    part(Wood, [1, 0, 0], [15, 1, 8]),
    part(Wood, [1, 5, 0], [15, 6, 8]),
    part(Wood, [1, 10, 0], [15, 11, 8]),
    part(Wood, [1, 15, 0], [15, 16, 8]),
]);

static MEDICAL_CABINET: [[FurnitureBox; 5]; 4] = orientations([
    part(Enamel, [2, 0, 1], [14, 16, 7]),
    part(Enamel, [3, 1, 7], [13, 15, 8]),
    part(MedicalMark, [7, 5, 8], [9, 11, 9]),
    part(MedicalMark, [5, 7, 8], [7, 9, 9]),
    part(MedicalMark, [9, 7, 8], [11, 9, 9]),
]);

static TOOLBOX: [[FurnitureBox; 6]; 4] = orientations([
    part(PaintedMetal, [1, 0, 4], [15, 5, 12]),
    part(Steel, [1, 5, 4], [15, 6, 12]),
    part(Steel, [7, 3, 12], [9, 6, 13]),
    part(Steel, [5, 6, 7], [6, 8, 9]),
    part(Steel, [10, 6, 7], [11, 8, 9]),
    part(Steel, [5, 8, 7], [11, 9, 9]),
]);

use crate::block::{ROAD_LANDING, ROAD_STEP};

static STEP: [[FurnitureBox; 1]; 4] = orientations([part(Gravel, [0, 0, 8], [16, 8, 16])]);
static LANDING: [FurnitureBox; 1] = [part(Gravel, [0, 0, 0], [16, 8, 16])];

pub fn road_step(block: u8) -> bool {
    (ROAD_STEP..=ROAD_LANDING).contains(&block)
}

/// Local solids for non-cubic blocks, shared by rays, Rapier and batch meshes.
pub fn block_parts(block: u8) -> Option<&'static [FurnitureBox]> {
    if block == ROAD_LANDING {
        return Some(&LANDING);
    }
    if road_step(block) {
        return Some(&STEP[(block - ROAD_STEP) as usize]);
    }
    furniture(block).map(|(kind, facing)| kind.boxes(facing))
}

const FIRST: u8 = 24;
const _: () =
    assert!(FIRST as usize + FurnitureKind::ALL.len() * 4 == crate::block::ROAD_STEP as usize);

impl FurnitureKind {
    /// Append-only groups of four. Only +Z is an inventory item.
    pub const fn block(self, facing: FurnitureFacing) -> u8 {
        FIRST + 4 * self as u8 + facing as u8
    }
}

pub fn furniture(block: u8) -> Option<(FurnitureKind, FurnitureFacing)> {
    let index = block.checked_sub(FIRST)? as usize;
    Some((
        *FurnitureKind::ALL.get(index / 4)?,
        FurnitureFacing::ALL[index % 4],
    ))
}

pub fn container_block(block: u8) -> bool {
    block == crate::block::CHEST || furniture(block).is_some_and(|(kind, _)| kind.is_storage())
}

pub fn rotate_block(block: u8, turns: u8) -> u8 {
    if (ROAD_STEP..ROAD_LANDING).contains(&block) {
        return ROAD_STEP + ((block - ROAD_STEP + turns % 4) % 4);
    }
    furniture(block).map_or(block, |(kind, facing)| kind.block(facing.rotated(turns)))
}

pub fn inventory_block(block: u8) -> u8 {
    if (ROAD_STEP..ROAD_LANDING).contains(&block) {
        return ROAD_STEP;
    }
    furniture(block).map_or(block, |(kind, _)| kind.block(FurnitureFacing::PosZ))
}

/// Face the player, snapping to a cardinal direction.
pub fn placed_block(block: u8, yaw: f32) -> u8 {
    let turns = (yaw / std::f32::consts::FRAC_PI_2).round() as i32;
    rotate_block(inventory_block(block), turns.rem_euclid(4) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use FurnitureFacing::*;
    use FurnitureKind::*;

    #[test]
    fn every_orientation_has_a_stable_name_and_drops_the_same_item() {
        for (kind, key) in FurnitureKind::ALL.into_iter().zip([
            "bed",
            "table",
            "chair",
            "cabinet",
            "shelf",
            "medical_cabinet",
            "toolbox",
        ]) {
            for (i, facing) in FurnitureFacing::ALL.into_iter().enumerate() {
                let block = kind.block(facing);
                assert_eq!(
                    crate::block::BLOCK_IDS[block as usize],
                    format!("game:furniture/{key}{}", ["", "_nx", "_nz", "_px"][i])
                );
                assert_eq!(furniture(block), Some((kind, facing)));
                assert_eq!(inventory_block(block), kind.block(PosZ));
                assert_eq!(
                    placed_block(block, (i as f32 - 4.) * std::f32::consts::FRAC_PI_2),
                    block
                );
            }
        }
        assert!(furniture(255).is_none());
    }

    #[test]
    fn storage_is_a_property_of_the_kind() {
        let storage: Vec<_> = FurnitureKind::ALL
            .into_iter()
            .filter(|kind| kind.is_storage())
            .collect();
        assert_eq!(storage, [Cabinet, Shelf, MedicalCabinet, Toolbox]);
    }

    #[test]
    fn turns_compose_like_structure_pieces_and_restore_every_part() {
        assert_eq!(PosZ.front_normal(), [0, 0, 1]);
        for facing in FurnitureFacing::ALL {
            let [x, y, z] = facing.front_normal();
            assert_eq!(facing.rotated(1).front_normal(), [-z, y, x]);
            assert_eq!(facing.rotated(4), facing);
            for piece in 0..4 {
                for site in 0..4 {
                    assert_eq!(
                        facing.rotated(piece).rotated(site),
                        facing.rotated(piece + site)
                    );
                }
            }
            for kind in FurnitureKind::ALL {
                let parts = kind.boxes(facing);
                let next = kind.boxes(facing.rotated(1));
                assert_eq!(parts.len(), next.len());
                for (a, b) in parts.iter().zip(next) {
                    assert_eq!(a.quarter_turn(), *b);
                }
            }
        }
    }

    #[test]
    fn bounds_are_exact_even_at_world_edges() {
        for kind in FurnitureKind::ALL {
            for facing in FurnitureFacing::ALL {
                let parts = kind.boxes(facing);
                assert!((1..=6).contains(&parts.len()));
                assert!(parts.iter().any(|p| p.min[1] == 0.0));
                for part in parts {
                    for cell in [[-32768, 0, 32767], [32767, 127, -32768]] {
                        let (lo, hi) = part.bounds_at(cell);
                        for i in 0..3 {
                            assert!(
                                0.0 <= part.min[i]
                                    && part.min[i] < part.max[i]
                                    && part.max[i] <= 1.0
                            );
                            assert_eq!((part.min[i] * 16.0).fract(), 0.0);
                            assert_eq!((part.max[i] * 16.0).fract(), 0.0);
                            assert_eq!(lo[i] - cell[i] as f32, part.min[i]);
                            assert_eq!(hi[i] - cell[i] as f32, part.max[i]);
                        }
                    }
                }
            }
        }
    }

    // Compare occupied sixteenths independently of the box corner transform.
    type Samples = [[[Option<FurnitureMaterial>; 16]; 16]; 16];

    fn samples(kind: FurnitureKind, facing: FurnitureFacing) -> Samples {
        let mut grid = [[[None; 16]; 16]; 16];
        for part in kind.boxes(facing) {
            let span = |i: usize| (part.min[i] * 16.0) as usize..(part.max[i] * 16.0) as usize;
            for x in span(0) {
                for y in span(1) {
                    for z in span(2) {
                        assert_eq!(
                            grid[x][y][z].replace(part.material),
                            None,
                            "overlap in {kind:?}"
                        );
                    }
                }
            }
        }
        grid
    }

    #[test]
    fn rotations_preserve_volume_gaps_and_materials_without_overlap() {
        for kind in FurnitureKind::ALL {
            for facing in FurnitureFacing::ALL {
                let grid = samples(kind, facing);
                let next = samples(kind, facing.rotated(1));
                let mut volume = 0;
                for (x, plane) in grid.iter().enumerate() {
                    for (y, row) in plane.iter().enumerate() {
                        for (z, sample) in row.iter().enumerate() {
                            assert_eq!(*sample, next[15 - z][y][x], "{kind:?} {facing:?}");
                            volume += usize::from(sample.is_some());
                        }
                    }
                }
                assert!((1..4096).contains(&volume));
            }
        }
    }

    #[test]
    fn characteristic_surfaces_and_clear_lines_face_positive_z() {
        let table = samples(Table, PosZ);
        assert!(table[8][6].iter().all(Option::is_none));
        assert_eq!(table[1][6][1], Some(Wood));
        assert!(table[8][11].iter().all(|m| *m == Some(Wood)));

        let chair = samples(Chair, PosZ);
        assert!(chair[2][12].iter().all(Option::is_none));
        assert_eq!(chair[8][12][4], Some(Wood));
        assert_eq!(chair[8][12][11], None);
        assert_eq!(chair[8][7][11], Some(Wood));

        let shelf = samples(Shelf, PosZ);
        assert!(shelf[8][7].iter().all(Option::is_none));
        assert_eq!(shelf[8][5][4], Some(Wood));
        assert_eq!(shelf[0][7][4], Some(Steel));

        let bed = samples(Bed, PosZ);
        assert_eq!(bed[8][9][4], Some(Pillow));
        assert_eq!(bed[8][7][14], Some(Bedding));
        assert_eq!(bed[8][9][14], None);
        assert_eq!(samples(Cabinet, PosZ)[5][8][11], Some(Steel));
        assert_eq!(samples(MedicalCabinet, PosZ)[8][8][8], Some(MedicalMark));
        let toolbox = samples(Toolbox, PosZ);
        assert_eq!(toolbox[8][4][12], Some(Steel));
        assert!(toolbox[8][7].iter().all(Option::is_none));
        assert_eq!(toolbox[8][8][8], Some(Steel));
    }
}
