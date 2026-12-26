//! One instantaneous sound on the resident grid. Use authoritative positions at
//! emission (e.g. chest height), then keep only the returned Heard observations.
//! Six face neighbours, one unit per metre plus absorption per occupied cell,
//! including both endpoints. No diagonal leaks between two touching corners.
//!
//! Pass nearby listeners from the spatial index. Rotate sources and, in dense
//! crowds, listener batches by stable ID outside this module. Bound calls per
//! tick as well as sharing a read budget. Suggested strengths: 7 steps, 15
//! melee, 21 construction. The open-air radius is strength - 1 in L1 cells.

mod samples;
mod search;

use self::samples::{Exhausted, Samples};
use exa_protocol::valid_voxel;
use exa_simulation::grid::Grid;

type Cell = [i32; 3];
type Position = [f32; 3];

pub(super) const MAX_LISTENERS: usize = 128;
const MAX_STRENGTH: u8 = 21;
const RADIUS: usize = MAX_STRENGTH as usize - 1;
// One origin + all shells in a 3D Manhattan ball (4d² + 2 cells per shell).
const MAX_CELLS: usize = 1 + 4 * RADIUS * (RADIUS + 1) * (2 * RADIUS + 1) / 6 + 2 * RADIUS;
pub(super) const MAX_READS: usize = MAX_CELLS + MAX_LISTENERS * RADIUS;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Heard {
    pub source: Position,
    pub strength: u8,
}

#[derive(Debug)]
pub(super) struct Propagation {
    source: Position,
    arrivals: Vec<(Cell, u8)>,
    pub reads: usize,
    pub exhausted: bool,
    #[cfg(test)]
    pub(super) peak_queue: usize,
}

impl Propagation {
    /// Only requested cells are recorded. On exhaustion, missing cells may be
    /// unresolved. Every positive result still has its exact best strength.
    pub(super) fn heard_at(&self, listener: Position) -> Option<Heard> {
        let p = cell(listener)?;
        let i = self.arrivals.binary_search_by_key(&p, |a| a.0).ok()?;
        Some(Heard {
            source: self.source,
            strength: self.arrivals[i].1,
        })
    }
}

fn cell(position: Position) -> Option<Cell> {
    let p = position.map(|v| v.floor() as i32);
    (position.into_iter().all(f32::is_finite) && valid_voxel(p)).then_some(p)
}

fn distance(a: Cell, b: Cell) -> u32 {
    a[0].abs_diff(b[0]) + a[1].abs_diff(b[1]) + a[2].abs_diff(b[2])
}

// Probe nearest cells first, breaking ties by coordinates. Distinct ears in
// the same cell share both the read cost and the resulting observation.
fn listener_cells(origin: Cell, strength: u8, listeners: &[Position]) -> Vec<(u32, Cell)> {
    let mut targets: Vec<_> = listeners
        .iter()
        .copied()
        .filter_map(cell)
        .map(|p| (distance(origin, p), p))
        .filter(|&(d, _)| d < u32::from(strength))
        .collect();
    targets.sort_unstable();
    targets.dedup();
    targets
}

enum Direct {
    Exact(u8),
    Search,
}

// Walk one monotone path backwards. With no interior absorption it attains
// the distance lower bound. The caller already paid for the origin and steps.
fn direct(
    samples: &mut Samples<'_>,
    origin: Cell,
    mut p: Cell,
    available: u8,
) -> Result<Direct, Exhausted> {
    if p == origin {
        return Ok(Direct::Exact(available));
    }
    let best = available.saturating_sub(samples.read(p)?);
    if best == 0 {
        return Ok(Direct::Exact(0));
    }
    for axis in [1, 0, 2] {
        while p[axis] != origin[axis] {
            p[axis] += (origin[axis] - p[axis]).signum();
            if p != origin && samples.read(p)? != 0 {
                return Ok(Direct::Search);
            }
        }
    }
    Ok(Direct::Exact(best))
}

/// Returns None for an oversized batch, never an order-dependent prefix.
/// The caller can debit the actual reads and check exhausted on each result.
pub(super) fn propagate(
    grid: &Grid,
    source: Position,
    strength: u8,
    listeners: &[Position],
    max_reads: usize,
) -> Option<Propagation> {
    if listeners.len() > MAX_LISTENERS {
        return None;
    }
    let mut samples = Samples::new(grid, max_reads);
    let mut result = Propagation {
        source,
        arrivals: Vec::new(),
        reads: 0,
        exhausted: false,
        #[cfg(test)]
        peak_queue: 0,
    };
    if let Some(origin) = cell(source) {
        result.exhausted = result
            .collect(&mut samples, origin, strength.min(MAX_STRENGTH), listeners)
            .is_err();
    }
    result.reads = samples.reads;
    result.arrivals.sort_unstable_by_key(|a| a.0);
    Some(result)
}

impl Propagation {
    fn collect(
        &mut self,
        samples: &mut Samples<'_>,
        origin: Cell,
        strength: u8,
        listeners: &[Position],
    ) -> Result<(), Exhausted> {
        let targets = listener_cells(origin, strength, listeners);
        if targets.is_empty() {
            return Ok(());
        }
        let power = strength.saturating_sub(samples.read(origin)?);
        let mut pending = Vec::new();
        for (d, p) in targets {
            if d >= u32::from(power) {
                break;
            }
            match direct(samples, origin, p, power - d as u8)? {
                Direct::Exact(0) => (),
                Direct::Exact(value) => self.arrivals.push((p, value)),
                Direct::Search => pending.push(p),
            }
        }
        if !pending.is_empty() {
            self.spread(samples, origin, power, &pending)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
