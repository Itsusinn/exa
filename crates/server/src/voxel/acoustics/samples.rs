//! Charge every terrain read to the same budget, including unknown cells.

use exa_protocol::{
    furniture, valid_block, AIR, BIRCH_LEAVES, CHEST, LEAVES, PINE_LEAVES, ROAD_LANDING, ROAD_STEP,
    WATER,
};
use exa_simulation::grid::Grid;

use super::{Cell, MAX_READS};

pub(super) struct Exhausted;

pub(super) struct Samples<'a> {
    grid: &'a Grid,
    limit: usize,
    pub(super) reads: usize,
}

impl<'a> Samples<'a> {
    pub(super) fn new(grid: &'a Grid, max_reads: usize) -> Self {
        Self {
            grid,
            limit: max_reads.min(MAX_READS),
            reads: 0,
        }
    }

    pub(super) fn read(&mut self, p: Cell) -> Result<u8, Exhausted> {
        // Spending the final read is allowed. Only a further request fails.
        if self.reads == self.limit {
            return Err(Exhausted);
        }
        self.reads += 1;
        Ok(absorption(self.grid.get(p)))
    }
}

// Only terrain absorbs sound. Unknown cells consume all remaining power.
fn absorption(block: u8) -> u8 {
    match block {
        AIR => 0,
        WATER | LEAVES | BIRCH_LEAVES | PINE_LEAVES | CHEST | ROAD_STEP..=ROAD_LANDING => 2,
        b if furniture(b).is_some() => 2,
        b if valid_block(b) => 7,
        _ => u8::MAX,
    }
}
