//! Local terrain routes. Only the shared character controller moves the actor.
//! Recheck cached segments against the live grid, and handle other actors,
//! steering, stalls and target changes in the caller.

mod search;
mod stand;
mod terrain;

use exa_simulation::grid::Grid;
pub(super) use terrain::segment_clear;

type Feet = [f32; 3];

pub(super) const MAX_EXPANSIONS: usize = 384;
const DIRECTIONS: [[i32; 2]; 4] = [[1, 0], [0, 1], [-1, 0], [0, -1]];

#[derive(Clone, Copy, Debug)]
pub(super) enum Goal {
    /// Reach the cell centre at the nearest half-metre foot level.
    At(Feet),
    /// Accept a visible stance within 1.25 m, including a neighboring cell.
    /// The caller still checks actor collisions and permission to attack.
    Approach(Feet),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    /// Invalid coordinates, unknown target or no supported start.
    InvalidEndpoint,
    OutOfRange,
    /// No path in the local walking graph.
    NoRoute,
    /// Work or storage cap reached. No partial route is returned.
    Exhausted,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Work {
    pub expanded: usize,
    pub checked: usize,
    pub discovered: usize,
    pub peak_queue: usize,
}

#[derive(Debug, PartialEq)]
pub(super) struct Search {
    pub route: Result<Vec<Feet>, Failure>,
    pub work: Work,
}

/// Unit-cost cardinal A*. A caller can debit a shared tick budget by
/// work.expanded (at most four neighbor checks each). An empty success
/// means already there. Otherwise steer to each waypoint in order.
pub(super) fn find_path(grid: &Grid, start: Feet, goal: Goal, budget: usize) -> Search {
    let mut work = Work::default();
    let route = search::route(grid, start, goal, budget.min(MAX_EXPANSIONS), &mut work);
    Search { route, work }
}

#[cfg(test)]
mod tests;
