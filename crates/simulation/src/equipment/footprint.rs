//! Integer build volume, including empty space inside the collision shapes.
use crate::grid::Grid;
use exa_model::{Equipment, CHUNK_EDGE};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Footprint {
    first: [i32; 3],
    last: [i32; 3],
}

impl Footprint {
    pub fn of(device: &Equipment) -> Self {
        let first = device.origin;
        let size = device.size();
        if size.contains(&0) {
            // Invalid draft dimensions have no enumerable cells.
            return Self {
                first: [0; 3],
                last: [-1; 3],
            };
        }
        // Match checked enumeration at i32::MAX. Callers still validate world bounds.
        let last = std::array::from_fn(|i| first[i].saturating_add(size[i] - 1));
        Self { first, last }
    }

    pub fn cell(position: [i32; 3]) -> Self {
        Self {
            first: position,
            last: position,
        }
    }

    /// The section starting at the given block origin.
    pub fn section(origin: [i32; 3]) -> Self {
        Self {
            first: origin,
            last: origin.map(|v| v.saturating_add(CHUNK_EDGE - 1)),
        }
    }

    /// Include all adjacent cells, even across edges and corners.
    pub fn with_border(self) -> Self {
        self.expanded(1)
    }

    /// Expand all six faces by the same number of blocks. Empty volumes stay empty.
    pub fn expanded(self, blocks: u16) -> Self {
        if !self.contains(self.first) {
            return self;
        }
        Self {
            first: self.first.map(|v| v.saturating_sub(i32::from(blocks))),
            last: self.last.map(|v| v.saturating_add(i32::from(blocks))),
        }
    }

    pub fn contains(self, cell: [i32; 3]) -> bool {
        (0..3).all(|i| (self.first[i]..=self.last[i]).contains(&cell[i]))
    }

    pub fn overlaps(self, other: Self) -> bool {
        (0..3).all(|i| self.first[i].max(other.first[i]) <= self.last[i].min(other.last[i]))
    }

    /// Saturating size for choosing between enumerating a volume and scanning a list.
    pub fn cell_count(self) -> usize {
        (0..3).fold(1usize, |size, i| {
            if self.last[i] < self.first[i] {
                return 0;
            }
            let span = self.first[i].abs_diff(self.last[i]) as usize;
            size.saturating_mul(span.saturating_add(1))
        })
    }

    /// Visit cells in Y, Z, X order, with X advancing fastest.
    pub fn cells(self) -> impl Iterator<Item = [i32; 3]> {
        self.positions(1)
    }

    /// Indices of intersecting cubes of EDGE cells per axis, including across zero.
    pub fn buckets<const EDGE: i32>(self) -> impl Iterator<Item = [i32; 3]> {
        const { assert!(EDGE > 0) }
        let index = |p: [i32; 3]| p.map(|v| v.div_euclid(EDGE));
        Self {
            first: index(self.first),
            last: index(self.last),
        }
        .cells()
    }

    pub fn sections(self) -> impl Iterator<Item = [i32; 3]> {
        Self {
            first: Grid::origin(self.first),
            last: Grid::origin(self.last),
        }
        .positions(CHUNK_EDGE as usize)
    }

    pub(crate) fn column_bounds(self) -> ([i32; 2], [i32; 2]) {
        let column = |p: [i32; 3]| [0, 2].map(|i| p[i].div_euclid(CHUNK_EDGE));
        (column(self.first), column(self.last))
    }

    fn positions(self, step: usize) -> impl Iterator<Item = [i32; 3]> {
        let axis = move |i: usize| (self.first[i]..=self.last[i]).step_by(step);
        axis(1).flat_map(move |y| axis(2).flat_map(move |z| axis(0).map(move |x| [x, y, z])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::equipment::Placement;
    use exa_model::{ColumnDesign, EquipmentKind, TankSize};
    use std::collections::BTreeSet;

    #[test]
    fn expansion_crosses_zero_and_saturates_at_coordinate_limits() {
        let p = Footprint::cell([-1, 1, 3]);
        assert_eq!(p.expanded(0), p);
        assert_eq!(p.expanded(2), p.with_border().with_border());
        assert_eq!(p.expanded(2).cell_count(), 125);
        assert_eq!(p.expanded(2).cells().count(), 125);
        assert!(p.expanded(u16::MAX).cell_count() > 100_000);
        assert_eq!(p.expanded(2).buckets::<4>().count(), 8);
        let end = Footprint::cell([i32::MIN, 0, i32::MAX]).expanded(2);
        assert_eq!(end.first, [i32::MIN, -2, i32::MAX - 2]);
        assert_eq!(end.last, [i32::MIN + 2, 2, i32::MAX]);
        assert_eq!(end.cell_count(), 45);
    }

    fn reference(device: &Equipment) -> Vec<[i32; 3]> {
        let [w, h, d] = device.size();
        let [x, y, z] = device.origin;
        let mut cells = Vec::new();
        for dy in 0..h {
            for dz in 0..d {
                for dx in 0..w {
                    if let (Some(x), Some(y), Some(z)) =
                        (x.checked_add(dx), y.checked_add(dy), z.checked_add(dz))
                    {
                        cells.push([x, y, z]);
                    }
                }
            }
        }
        cells
    }

    fn verify(device: &Equipment) {
        let cells = reference(device);
        let volume = Footprint::of(device);
        assert!(volume.cells().eq(cells.iter().copied()));
        let sections: BTreeSet<_> = cells.iter().copied().map(Grid::origin).collect();
        assert_eq!(volume.sections().count(), sections.len());
        assert_eq!(volume.sections().collect::<BTreeSet<_>>(), sections);
        let buckets: BTreeSet<_> = cells.iter().map(|p| p.map(|v| v.div_euclid(4))).collect();
        assert_eq!(volume.buckets::<4>().count(), buckets.len());
        assert_eq!(volume.buckets::<4>().collect::<BTreeSet<_>>(), buckets);
        let mut probes = vec![device.origin, [0; 3], [i32::MAX; 3], [i32::MIN; 3]];
        for &corner in cells.first().into_iter().chain(cells.last()) {
            probes.push(corner);
            for i in 0..3 {
                for delta in [-1, 1] {
                    let mut point = corner;
                    point[i] = point[i].saturating_add(delta);
                    probes.push(point);
                }
            }
        }
        for p in probes {
            let occupied = cells.contains(&p);
            assert_eq!(volume.contains(p), occupied);
            assert_eq!(volume.overlaps(Footprint::cell(p)), occupied);
            assert_eq!(Footprint::cell(p).overlaps(volume), occupied);
        }
    }

    #[test]
    fn configured_volumes_match_checked_voxels_at_seams_and_integer_limits() {
        for kind in EquipmentKind::ALL {
            let placement = Placement {
                kind,
                axis: 0,
                tank_size: matches!(kind, EquipmentKind::Tank | EquipmentKind::Vessel).then_some(
                    TankSize {
                        diameter: 6,
                        height: 12,
                    },
                ),
                column_design: kind.is_column().then(|| ColumnDesign {
                    diameter: 6,
                    ..Default::default()
                }),
            };
            for origin in [
                [-17, 15, -1],
                [15, 30, 31],
                [i32::MIN; 3],
                [i32::MAX - 1; 3],
            ] {
                verify(&placement.clone().at_origin(origin, None, 1, 0));
            }
        }
    }

    #[test]
    fn bordered_sections_cover_exactly_one_extra_cell_on_every_side() {
        for origin in [[-16, 0, 16], [i32::MIN; 3], [i32::MAX - 15; 3]] {
            let section = Footprint::section(origin);
            assert_eq!(section.cells().count(), 4096);
            let expanded = section.with_border();
            let mut expected = BTreeSet::new();
            for p in section.cells() {
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            let d = [dx, dy, dz];
                            expected.insert(std::array::from_fn(|i| p[i].saturating_add(d[i])));
                        }
                    }
                }
            }
            assert_eq!(expanded.cells().collect::<BTreeSet<_>>(), expected);
        }
    }

    #[test]
    fn zero_sized_draft_has_no_cells_or_sections_even_when_inside_a_tank() {
        let mut tank = Placement {
            kind: EquipmentKind::Tank,
            axis: 0,
            tank_size: None,
            column_design: None,
        }
        .at_origin([-1; 3], None, 1, 0);
        let full = Footprint::of(&tank);
        tank.tank_size = Some(TankSize {
            diameter: 2,
            height: 0,
        });
        verify(&tank);
        assert_eq!(Footprint::of(&tank).with_border().cells().count(), 0);
        let empty = Footprint::of(&tank);
        assert_eq!(empty.cell_count(), 0);
        assert!(!full.overlaps(empty));
        let across_zero = Footprint::cell([0; 3]).expanded(1);
        assert!(!across_zero.overlaps(empty));
        assert!(!empty.overlaps(across_zero));
    }
}
