//! Bounded cardinal A*. Only an admitted improvement may change a parent.

use super::stand::Stand;
use super::terrain::{anchor, traversable};
use super::{Failure, Feet, Goal, Work, DIRECTIONS};
use exa_protocol::{valid_block, valid_position};
use exa_simulation::{clear_line_grid, distance, grid::Grid};
use std::cmp::Reverse;
use std::collections::{btree_map::Entry, BTreeMap, BinaryHeap};

pub(super) const MAX_NODES: usize = 512;
pub(super) const MAX_WAYPOINTS: usize = 64;

impl Goal {
    fn reached(self, grid: &Grid, stand: Stand, end: Stand) -> bool {
        match self {
            Self::At(_) => stand == end,
            Self::Approach(target) => {
                let p = stand.feet();
                let chest = |[x, y, z]: Feet| [x, y + 1., z];
                (p[1] - target[1]).abs() <= 0.52
                    && distance(p, target) <= 1.25
                    && clear_line_grid(chest(p), chest(target), grid)
            }
        }
    }
}

pub(super) fn route(
    grid: &Grid,
    start: Feet,
    goal: Goal,
    budget: usize,
    work: &mut Work,
) -> Result<Vec<Feet>, Failure> {
    let (target, allowance) = match goal {
        Goal::At(p) => (p, 0),
        Goal::Approach(p) => (p, 2),
    };
    if !valid_position(start)
        || !valid_position(target)
        || !valid_block(grid.get(target.map(|v| v.floor() as i32)))
    {
        return Err(Failure::InvalidEndpoint);
    }
    if budget == 0 {
        return Err(Failure::Exhausted);
    }
    let origin = anchor(grid, start).ok_or(Failure::InvalidEndpoint)?;
    let end = Stand::nearest(target);
    if !end.inside(origin) {
        return Err(Failure::OutOfRange);
    }
    let mut frontier = Frontier::new(origin, end, allowance);
    work.discovered = 1;
    work.peak_queue = 1;
    while let Some(Reverse((_, _, here, cost))) = frontier.queue.pop() {
        if frontier.seen[&here].cost != cost {
            continue;
        }
        // Reaching a goal and dropping stale entries consume no expansions.
        if goal.reached(grid, here, end) {
            return frontier.path(start, here, cost);
        }
        if work.expanded == budget {
            return Err(Failure::Exhausted);
        }
        work.expanded += 1;
        frontier.expand(grid, here, cost + 1, work)?;
    }
    Err(Failure::NoRoute)
}

struct Arrival {
    cost: i32,
    parent: Stand,
}

// A nearby stance may save up to two horizontal edges. Break cost ties
// by remaining distance then XYZ, independent of insertion order.
type Priority = Reverse<(i32, i32, Stand, i32)>;

fn priority(stand: Stand, cost: i32, end: Stand, allowance: i32) -> Priority {
    let h = stand.estimate(end);
    Reverse((cost + (h - allowance).max(0), h, stand, cost))
}

struct Frontier {
    origin: Stand,
    end: Stand,
    allowance: i32,
    queue: BinaryHeap<Priority>,
    seen: BTreeMap<Stand, Arrival>,
}

impl Frontier {
    fn new(origin: Stand, end: Stand, allowance: i32) -> Self {
        Self {
            origin,
            end,
            allowance,
            queue: BinaryHeap::from([priority(origin, 0, end, allowance)]),
            seen: BTreeMap::from([(
                origin,
                Arrival {
                    cost: 0,
                    parent: origin,
                },
            )]),
        }
    }

    fn expand(
        &mut self,
        grid: &Grid,
        here: Stand,
        cost: i32,
        work: &mut Work,
    ) -> Result<(), Failure> {
        for delta in DIRECTIONS {
            work.checked += 1;
            let Some(next) = here.neighbor(grid, delta) else {
                continue;
            };
            if !next.inside(self.origin) {
                continue;
            }
            let slot = self.seen.entry(next);
            if matches!(&slot, Entry::Occupied(old) if old.get().cost <= cost)
                || !traversable(grid, here, next)
            {
                continue;
            }
            // Requeueing uses a heap slot but no additional discovery.
            if self.queue.len() == MAX_NODES
                || (work.discovered == MAX_NODES && matches!(slot, Entry::Vacant(_)))
            {
                return Err(Failure::Exhausted);
            }
            slot.insert_entry(Arrival { cost, parent: here });
            self.queue
                .push(priority(next, cost, self.end, self.allowance));
            work.discovered = self.seen.len();
            work.peak_queue = work.peak_queue.max(self.queue.len());
        }
        Ok(())
    }

    fn path(&self, start: Feet, mut here: Stand, cost: i32) -> Result<Vec<Feet>, Failure> {
        let recenter = start != self.origin.feet();
        let len = cost as usize + usize::from(recenter);
        if len > MAX_WAYPOINTS {
            return Err(Failure::Exhausted);
        }
        let mut path = Vec::with_capacity(len);
        while here != self.origin {
            path.push(here.feet());
            here = self.seen[&here].parent;
        }
        if recenter {
            path.push(self.origin.feet());
        }
        path.reverse();
        Ok(path)
    }
}
