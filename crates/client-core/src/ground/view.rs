//! Construction needs exact occupied cells, independent of item order.
//! Count co-located rows while assembling pages, then only touch removed rows.
use super::{GroundCache, GroundItem3d};
use exa_simulation::equipment::Footprint;
use std::collections::{HashMap, HashSet};

type Cell = [i32; 3];

fn cell(row: &GroundItem3d) -> Cell {
    row.position.map(|v| v.floor() as i32)
}

#[derive(Default)]
pub(super) struct PagedIndex {
    ids: HashSet<u32>,
    counts: HashMap<Cell, u32>,
}

impl PagedIndex {
    pub(super) fn reserve(&mut self, total: usize) {
        self.ids.reserve(total);
        self.counts.reserve(total);
    }

    pub(super) fn contains(&self, id: u32) -> bool {
        self.ids.contains(&id)
    }

    pub(super) fn insert(&mut self, row: &GroundItem3d) {
        self.ids.insert(row.id);
        *self.counts.entry(cell(row)).or_default() += 1;
    }

    // A delta contains at most 16 IDs. Only removed rows need an index update.
    pub(super) fn apply_removals(&mut self, rows: &mut Vec<GroundItem3d>, ids: &[u32]) {
        match ids {
            [id] => self.remove_matching(rows, |candidate| candidate == *id),
            batch => self.remove_matching(rows, |candidate| batch.contains(&candidate)),
        }
    }

    fn remove_matching(&mut self, rows: &mut Vec<GroundItem3d>, remove: impl Fn(u32) -> bool) {
        rows.retain(|row| {
            if remove(row.id) {
                self.remove(row);
                false
            } else {
                true
            }
        });
    }

    fn remove(&mut self, row: &GroundItem3d) {
        self.ids.remove(&row.id);
        let key = cell(row);
        let count = self.counts.get_mut(&key).expect("published ground cell");
        *count -= 1;
        if *count == 0 {
            self.counts.remove(&key);
        }
    }
}

/// Read-only access to one published set. Small and offline lists are scanned directly.
pub struct GroundView<'a> {
    rows: &'a [GroundItem3d],
    index: Option<&'a PagedIndex>,
}

impl GroundCache {
    pub(crate) fn view(&self) -> GroundView<'_> {
        let rows = self.rows();
        GroundView {
            rows,
            index: (rows.len() > exa_protocol::frontier::ground::INLINE_LIMIT)
                .then_some(&self.index),
        }
    }
}

impl<'a> GroundView<'a> {
    pub(crate) fn unindexed(rows: &'a [GroundItem3d]) -> Self {
        Self { rows, index: None }
    }

    pub fn contains_id(&self, id: u32) -> bool {
        match self.index {
            Some(index) => index.contains(id),
            None => self.rows.iter().any(|row| row.id == id),
        }
    }

    pub fn at_cell(&self, position: Cell) -> bool {
        match self.index {
            Some(index) => index.counts.contains_key(&position),
            None => self.rows.iter().any(|row| cell(row) == position),
        }
    }

    pub fn occupies(&self, volume: Footprint) -> bool {
        match self.index {
            Some(index) if volume.cell_count() <= self.rows.len() => {
                volume.cells().any(|p| index.counts.contains_key(&p))
            }
            Some(index) => index.counts.keys().any(|&p| volume.contains(p)),
            None => self.rows.iter().any(|row| volume.contains(cell(row))),
        }
    }
}
