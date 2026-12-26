//! Spatial lookups keep the authoritative vector's order across cell seams.
use super::GroundStore;
use exa_protocol::{frontier::ground::INLINE_LIMIT, GroundItem3d};
use exa_simulation::equipment::Footprint;

// A two-metre pickup radius intersects at most eight buckets.
const EDGE: i32 = 4;
type Cell = [i32; 3];

fn cell(point: [f32; 3]) -> Cell {
    point.map(|v| (v.floor() as i32).div_euclid(EDGE))
}

#[derive(Debug)]
pub(super) struct Cells(Vec<(Cell, u32)>);

impl Cells {
    fn build(items: &[GroundItem3d]) -> Self {
        let mut entries: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                (
                    cell(item.position),
                    u32::try_from(i).expect("bounded ground index"),
                )
            })
            .collect();
        entries.sort_unstable();
        Self(entries)
    }

    fn indices(&self, key: Cell) -> impl Iterator<Item = usize> + '_ {
        let start = self.0.partition_point(|&(other, _)| other < key);
        self.0[start..]
            .iter()
            .take_while(move |&&(other, _)| other == key)
            .map(|&(_, i)| i as usize)
    }

    fn remove(&mut self, item: &GroundItem3d, index: usize) {
        let index = u32::try_from(index).expect("bounded ground index");
        let key = (cell(item.position), index);
        let at = self.0.binary_search(&key).expect("indexed ground item");
        self.0.remove(at);
        // Verified pickup preserves order by shifting the vector suffix.
        for (_, i) in &mut self.0 {
            *i -= u32::from(*i > index);
        }
    }
}

impl GroundStore {
    // Inline snapshots are already small enough to scan directly.
    pub(super) fn local_index(&self) -> Option<&Cells> {
        (self.items.len() > INLINE_LIMIT)
            .then(|| self.cells.get_or_init(|| Cells::build(&self.items)))
    }

    pub(super) fn remove_from_index(&mut self, item: &GroundItem3d, index: usize) {
        if self.items.len() <= INLINE_LIMIT {
            self.cells.take();
        } else if let Some(cells) = self.cells.get_mut() {
            cells.remove(item, index);
        }
    }

    fn first_in(&self, volume: Footprint, matches: impl Fn([f32; 3]) -> bool) -> Option<usize> {
        let Some(cells) = self
            .local_index()
            .filter(|_| volume.cell_count() <= self.items.len())
        else {
            return self.items.iter().position(|item| matches(item.position));
        };
        // Each run is sorted by original ordinal, not by item ID or distance.
        let mut best = self.items.len();
        for key in volume.buckets::<EDGE>() {
            for i in cells.indices(key) {
                if i >= best {
                    break;
                }
                if matches(self.items[i].position) {
                    best = i;
                    break;
                }
            }
        }
        (best < self.items.len()).then_some(best)
    }

    /// The predicate enforces the exact range and line of sight.
    pub(in crate::voxel) fn first_near(
        &self,
        center: [f32; 3],
        range: u16,
        reachable: impl Fn([f32; 3]) -> bool,
    ) -> Option<usize> {
        let origin = center.map(|v| v.floor() as i32);
        self.first_in(Footprint::cell(origin).expanded(range), reachable)
    }

    pub(in crate::voxel) fn occupies(&self, volume: Footprint) -> bool {
        self.first_in(volume, |p| volume.contains(p.map(|v| v.floor() as i32)))
            .is_some()
    }
}
