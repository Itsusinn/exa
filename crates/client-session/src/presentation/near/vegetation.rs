use super::Neighborhood;
use exa_protocol::{
    AIR, BASALT, BIRCH_LEAVES, CLAY, DIRT, GRASS, GRAVEL, LEAVES, MOSS_STONE, PINE_LEAVES, SAND,
    SANDSTONE, SNOW, STONE,
};
use exa_simulation::equipment::Footprint;
use std::collections::BinaryHeap;

/// Stable R7 indices shared by anchor buckets and the renderer's mesh atlas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum VegetationKind {
    Broadleaf = 0,
    Birch = 1,
    Pine = 2,
    Grass = 3,
    Flower = 4,
    Shrub = 5,
    Pebble = 6,
    Litter = 7,
    Straw = 8,
    Rush = 9,
    FrostRock = 10,
}
use VegetationKind::*;

impl VegetationKind {
    pub const ALL: [Self; 11] = [
        Broadleaf, Birch, Pine, Grass, Flower, Shrub, Pebble, Litter, Straw, Rush, FrostRock,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Broadleaf => "broadleaf",
            Birch => "birch",
            Pine => "pine",
            Grass => "grass",
            Flower => "flower",
            Shrub => "shrub",
            Pebble => "pebble",
            Litter => "litter",
            Straw => "straw",
            Rush => "rush",
            FrostRock => "frost_rock",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    fn capacity(self) -> usize {
        match self {
            Broadleaf | Birch | Pine => 128,
            Grass => 112,
            Flower | Pebble => 24,
            Shrub => 12,
            Litter => 48,
            Straw => 22,
            Rush => 36,
            FrostRock => 16,
        }
    }

    fn jitter(self) -> bool {
        match self {
            Broadleaf | Birch | Pine | Shrub => false,
            Grass | Flower | Pebble | Litter | Straw | Rush | FrostRock => true,
        }
    }
}

// Doubled world coordinates preserve exact face centres and distinguish all axes.
type Point = [i32; 3];
#[derive(Default)]
pub struct Anchors([BinaryHeap<(u32, Point)>; VegetationKind::ALL.len()]);

fn hash([x, y, z]: Point) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1)
        ^ (y as u32).wrapping_mul(0x85eb_ca77)
        ^ (z as u32).wrapping_mul(0xc2b2_ae3d).rotate_left(13);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

fn leaf(block: u8) -> Option<VegetationKind> {
    match block {
        LEAVES => Some(Broadleaf),
        BIRCH_LEAVES => Some(Birch),
        PINE_LEAVES => Some(Pine),
        _ => None,
    }
}

// One 18-bit X row per Y/Z pair. Rasterize the few local build volumes once
// on the mesh worker, including equipment anchored in adjacent columns.
pub(super) struct Habitat<'a> {
    terrain: &'a Neighborhood,
    rows: Vec<u32>,
}

impl<'a> Habitat<'a> {
    pub fn new(terrain: &'a Neighborhood, devices: &[Footprint]) -> Self {
        let mut rows = Vec::new();
        if !devices.is_empty() {
            rows.resize(18 * 18, 0);
            for device in devices {
                for cell in device.cells() {
                    let [x, y, z] = Self::local(terrain, cell);
                    if x < 18 && y < 18 && z < 18 {
                        rows[z + 18 * y] |= 1 << x;
                    }
                }
            }
        }
        Self { terrain, rows }
    }

    fn local(terrain: &Neighborhood, cell: Point) -> [usize; 3] {
        std::array::from_fn(|i| (cell[i] - terrain.origin[i] + 1) as usize)
    }

    fn occupied(&self, cell: Point) -> bool {
        if self.rows.is_empty() {
            return false;
        }
        let [x, y, z] = Self::local(self.terrain, cell);
        self.rows[z + 18 * y] & (1 << x) != 0
    }
}

fn ground(
    terrain: &Neighborhood,
    [x, y, z]: Point,
    block: u8,
    roll: u32,
    wet: bool,
) -> Option<VegetationKind> {
    // Offset overlapping patch scales across section boundaries. Only compute
    // the noise on the surfaces that need it.
    let patch = || {
        hash([x.div_euclid(6), 1, z.div_euclid(6)]) % 44
            + hash([(x + 1).div_euclid(3), 2, (z - 1).div_euclid(3)]) % 29
    };
    match block {
        GRASS | DIRT => {
            // Stop at the first obstruction. Never infer canopy through a roof or missing section.
            if roll < 54 {
                for dy in 2..=9 {
                    let above = terrain.canopy_block([x, y + dy, z]);
                    if above != AIR {
                        if leaf(above).is_some() {
                            return Some(Litter);
                        }
                        break;
                    }
                }
            }
            if block == DIRT {
                return (roll < 6).then_some(Pebble);
            }
            let patch = patch();
            match roll {
                0..=2 if patch > 24 => Some(Shrub),
                3..=11 if patch > 42 => Some(Flower),
                _ if roll < 6 + patch => Some(Grass),
                _ => None,
            }
        }
        // Reuse V4's four horizontal neighbours. Water above the surface
        // already excludes it; ice and unknown cells do not form banks.
        SAND | CLAY | GRAVEL if wet && roll < 42 => Some(Rush),
        CLAY if roll < 10 + patch() / 3 => Some(Rush),
        SAND if !wet && roll >= 2 && roll < 4 + patch() / 5 => Some(Straw),
        SNOW if roll < 4 + patch() / 9 => Some(FrostRock),
        GRAVEL if roll < 14 => Some(Pebble),
        MOSS_STONE if roll < 9 => Some(Pebble),
        STONE | BASALT | SANDSTONE if roll < 4 => Some(Pebble),
        SAND if roll < 2 => Some(Pebble),
        _ => None,
    }
}

impl Anchors {
    pub(super) fn consider_faces(
        &mut self,
        habitat: &Habitat<'_>,
        cell: Point,
        block: u8,
        neighbors: [u8; 6],
        mask: u8,
        wet: bool,
    ) {
        let candidates = if leaf(block).is_some() {
            mask
        } else {
            mask & (1 << 3)
        };
        if candidates == 0 {
            return;
        }
        for (face, neighbor) in neighbors.into_iter().enumerate() {
            if candidates & (1 << face) != 0 && neighbor == AIR {
                self.consider(
                    habitat,
                    cell,
                    crate::mesh::NORMALS[face].map(|n| n as i32),
                    block,
                    wet,
                );
            }
        }
    }

    fn consider(
        &mut self,
        habitat: &Habitat<'_>,
        cell: Point,
        normal: Point,
        block: u8,
        wet: bool,
    ) {
        let centre = std::array::from_fn(|i| cell[i] * 2 + 1 + normal[i]);
        let sample = hash(centre);
        let roll = sample % 100;
        let adjacent = std::array::from_fn(|i| cell[i] + normal[i]);
        let kind = if let Some(kind) = leaf(block) {
            if roll >= 58 {
                return;
            }
            kind
        } else {
            if normal != [0, 1, 0] || roll >= 78 {
                return;
            }
            let Some(kind) = ground(habitat.terrain, cell, block, roll, wet) else {
                return;
            };
            kind
        };
        if habitat.occupied(adjacent) {
            return;
        }
        self.insert(kind, centre, sample);
    }

    fn insert(&mut self, kind: VegetationKind, centre: Point, sample: u32) {
        // Keep the lowest priorities. One edit can displace at most one other
        // candidate per insertion, without favouring the first scanned rows.
        let bucket = &mut self.0[kind as usize];
        let entry = (sample, centre);
        if bucket.len() < kind.capacity() {
            bucket.push(entry);
        } else if let Some(mut worst) = bucket.peek_mut() {
            if entry < *worst {
                *worst = entry;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(BinaryHeap::is_empty)
    }

    /// Return nonempty categories and world positions in R7 order. Keep canopies and bushes at face centers.
    /// Apply deterministic X/Z jitter to other ground cover and write directly to the host instance buffer.
    pub fn into_groups(
        self,
    ) -> impl Iterator<Item = (&'static str, impl ExactSizeIterator<Item = [f32; 3]>)> {
        VegetationKind::ALL
            .into_iter()
            .zip(self.0)
            .filter(|(_, bucket)| !bucket.is_empty())
            .map(|(kind, bucket)| {
                let jitter = kind.jitter();
                let points = bucket.into_iter().map(move |(sample, centre)| {
                    let mut p = centre.map(|v| v as f32 * 0.5);
                    if jitter {
                        let offset = |byte: u8| (f32::from(byte) - 127.5) / 1600.0;
                        p[0] += offset((sample >> 8) as u8);
                        p[2] += offset((sample >> 16) as u8);
                    }
                    p
                });
                (kind.name(), points)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::super::terrain_surfaces;
    use super::*;
    use crate::session::Model;
    use exa_protocol::WATER;

    const ORIGIN: Point = [-16, 0, -16];
    fn floor(y: i32, block: u8) -> Model {
        let mut model = Model::default();
        assert!(model.terrain.apply_chunk(ORIGIN, &[AIR; 4096]));
        for x in -16..0 {
            for z in -16..0 {
                model.terrain.set([x, y, z], block);
            }
        }
        model
    }
    fn points(model: &Model, kind: VegetationKind) -> Vec<(u32, Point)> {
        let mut anchors = terrain_surfaces(model, ORIGIN).2;
        std::mem::take(&mut anchors.0[kind as usize]).into_sorted_vec()
    }

    #[test]
    fn host_groups_keep_negative_centres_and_only_jitter_low_ground_cover() {
        let mut anchors = Anchors::default();
        assert!(anchors.is_empty());
        let kinds = [
            Broadleaf, Birch, Pine, Grass, Flower, Shrub, Pebble, Litter, Straw, Rush, FrostRock,
        ];
        for kind in kinds {
            anchors.insert(kind, [-3, 8, -1], 0x00ff_0000);
        }
        assert!(!anchors.is_empty());
        let groups: Vec<_> = anchors.into_groups().collect();
        assert_eq!(groups.len(), kinds.len());
        for ((name, mut points), expected) in groups.into_iter().zip(kinds) {
            assert_eq!(name, expected.name());
            assert_eq!(points.len(), 1);
            let offset = match name {
                "broadleaf" | "birch" | "pine" | "shrub" => 0.,
                _ => 127.5 / 1600.,
            };
            assert_eq!(points.next(), Some([-1.5 - offset, 4., -0.5 + offset]));
        }
    }

    #[test]
    fn negative_ground_is_stable_and_local_edits_remove_only_their_anchor() {
        let mut model = floor(4, GRASS);
        let mut expected = points(&model, Grass);
        assert!(!expected.is_empty());
        assert_eq!(expected, points(&model, Grass));
        let (_, [x, y, z]) = expected.remove(0);
        assert!(x < 0 && z < 0);
        assert_eq!(y, 10);
        let cell = [x.div_euclid(2), 4, z.div_euclid(2)];
        model.terrain.set(cell, AIR);
        let actual = points(&model, Grass);
        assert!(actual.starts_with(&expected));
        assert!(!actual.iter().any(|e| e.1 == [x, y, z]));
        model.terrain.set(cell, GRASS);
        for obstruction in [STONE, WATER] {
            model.terrain.set([cell[0], 5, cell[2]], obstruction);
            assert!(!points(&model, Grass).iter().any(|e| e.1 == [x, y, z]));
        }
    }

    #[test]
    fn unknown_ceiling_and_water_are_not_air() {
        let mut model = floor(15, GRASS);
        let above = [-16, 16, -16];
        assert!(points(&model, Grass).is_empty());
        assert!(model.terrain.apply_chunk(above, &[AIR; 4096]));
        assert!(!points(&model, Grass).is_empty());
        for x in -16..0 {
            for z in -16..0 {
                model.terrain.set([x, 16, z], WATER);
            }
        }
        assert!(points(&model, Grass).is_empty());
    }

    #[test]
    fn canopy_species_use_exposed_faces_and_cast_litter_only_through_air() {
        let mut model = floor(4, DIRT);
        assert!(points(&model, Litter).is_empty());
        for (block, kind) in [
            (LEAVES, Broadleaf),
            (BIRCH_LEAVES, Birch),
            (PINE_LEAVES, Pine),
        ] {
            for x in -16..0 {
                for z in -16..0 {
                    model.terrain.set([x, 9, z], block);
                }
            }
            let leaves = points(&model, kind);
            assert!(!leaves.is_empty());
            assert!(leaves.iter().all(|(_, p)| matches!(p[1], 18 | 20)));
            assert!(!points(&model, Litter).is_empty());
        }
        for x in -16..0 {
            for z in -16..0 {
                model.terrain.set([x, 7, z], STONE);
            }
        }
        assert!(points(&model, Litter).is_empty());
    }

    #[test]
    fn ground_variants_require_known_air_and_follow_bank_edits_across_columns() {
        for (block, kind) in [(SAND, Straw), (CLAY, Rush), (SNOW, FrostRock)] {
            let mut model = floor(4, block);
            let anchors = points(&model, kind);
            assert!(!anchors.is_empty());
            for cover in [WATER, STONE, AIR] {
                for x in -16..0 {
                    for z in -16..0 {
                        model.terrain.set([x, 5, z], cover);
                    }
                }
                let updated = points(&model, kind);
                if cover == AIR {
                    assert_eq!(updated, anchors);
                } else {
                    assert!(updated.is_empty());
                }
            }
        }
        let mut model = floor(4, SAND);
        let dry = points(&model, Straw);
        assert!(points(&model, Rush).is_empty());
        assert!(model.terrain.apply_chunk([0, 0, -16], &[AIR; 4096]));
        for neighbor in [WATER, exa_protocol::ICE, AIR] {
            for z in -16..0 {
                model.terrain.set([0, 4, z], neighbor);
            }
            let reeds = points(&model, Rush);
            if neighbor == WATER {
                assert!(!reeds.is_empty());
                assert!(reeds.iter().all(|(_, p)| p[0] == -1));
                assert!(points(&model, Straw).iter().all(|(_, p)| p[0] != -1));
            } else {
                assert!(reeds.is_empty());
                assert_eq!(points(&model, Straw), dry);
            }
        }
    }

    #[test]
    fn per_kind_caps_keep_the_same_subset_in_reverse_order() {
        for kind in [
            Broadleaf, Birch, Pine, Grass, Flower, Shrub, Pebble, Litter, Straw, Rush, FrostRock,
        ] {
            let mut a = Anchors::default();
            let mut b = Anchors::default();
            for i in 0..512 {
                let p = [i, 0, 1];
                let q = [511 - i, 0, 1];
                a.insert(kind, p, hash(p));
                b.insert(kind, q, hash(q));
            }
            let index = kind as usize;
            assert_eq!(a.0[index].len(), kind.capacity());
            assert_eq!(
                a.0[index].clone().into_sorted_vec(),
                b.0[index].clone().into_sorted_vec()
            );
        }
    }
}
