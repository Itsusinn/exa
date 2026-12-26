//! Coarse and fine A* passes for a single exit pair.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use super::{
    distance, land_cost, reconstruct, xz, Band, Grades, Landing, Node, Point, RoadBounds,
    RoadRoute, RoadSurface, RouteError, State, Terrain, Xz, MAX_SAMPLES,
};

const DIRECTIONS: [Xz; 4] = [[1, 0], [0, 1], [-1, 0], [0, -1]];
const MAX_NODES: usize = 24_576;
const TURN_STRIDE: i32 = 5;
const EXIT_RADIUS: u32 = 8;

/// Both endpoints are solid road centers. Reserve each town as Blocked except
/// the three cells across its exit, supplied as Land at the town road height.
/// Sample water at its top (currently Y=24). Use the same world-coordinate
/// function regardless of which columns have been loaded.
/// Returns the lexicographically smaller endpoint first. A bounded search can
/// fail even when a longer or more expensive alternative exists.
pub(crate) fn plan_road(
    seed: u64,
    a: Point,
    b: Point,
    bounds: RoadBounds,
    sample: impl FnMut(i32, i32) -> RoadSurface,
) -> Result<RoadRoute, RouteError> {
    let (start, goal) = (a.min(b), a.max(b));
    let max_length = bounds.length_limit(a, b)?;
    let mut terrain = Terrain {
        bounds,
        sample,
        cache: HashMap::new(),
    };
    terrain.validate_exit(start)?;
    terrain.validate_exit(goal)?;

    let mut search = Search {
        seed,
        start,
        goal,
        max_length,
        terrain,
        nodes: Vec::new(),
        frontier: Frontier::default(),
    };
    for pass in [Pass::Coarse, Pass::Fine] {
        if let Some(route) = search.run_pass(pass)? {
            return Ok(route);
        }
    }
    Err(RouteError::NoRoute)
}

#[derive(Clone, Copy)]
enum Pass {
    Coarse,
    Fine,
}

impl Pass {
    // Reserve half the nodes and roughly a third of the samples for the retry.
    // Check between expansions, including before accepting a queued goal.
    fn should_retry(self, nodes: usize, samples: usize) -> bool {
        matches!(self, Self::Coarse) && (nodes >= MAX_NODES / 2 || samples >= MAX_SAMPLES * 2 / 3)
    }

    // Only turn candidates are thinned out. Both passes check every strip.
    fn can_turn(self, State { pos, dir, .. }: State, start: Point, goal: Point) -> bool {
        let axis = if dir[0] != 0 { 0 } else { 2 };
        matches!(self, Self::Fine)
            || pos[axis].rem_euclid(TURN_STRIDE) == 0
            || pos[axis] == goal[axis]
            || distance(pos, start).min(distance(pos, goal)) <= EXIT_RADIUS
    }
}

struct Search<F> {
    seed: u64,
    start: Point,
    goal: Point,
    max_length: u32,
    // The cache and all admitted nodes (even those still queued) count across
    // both passes. Node IDs also break score ties and index parent links.
    terrain: Terrain<F>,
    nodes: Vec<Node>,
    frontier: Frontier,
}

#[derive(Default)]
struct Frontier {
    // Membership only. Neither hash map determines traversal order.
    seen: HashMap<(Xz, Xz), u16>,
    queue: BinaryHeap<Reverse<(u32, u32, u64, usize)>>,
}

impl<F: FnMut(i32, i32) -> RoadSurface> Search<F> {
    fn run_pass(&mut self, pass: Pass) -> Result<Option<RoadRoute>, RouteError> {
        self.seed_frontier()?;
        while let Some(Reverse((_, _, _, id))) = self.frontier.queue.pop() {
            if pass.should_retry(self.nodes.len(), self.terrain.cache.len()) {
                break;
            }
            if self.nodes[id].state.pos == self.goal {
                if let Some(route) = reconstruct(&self.nodes, id) {
                    return Ok(Some(route));
                }
                continue;
            }
            self.expand(id, pass)?;
        }
        Ok(None)
    }

    fn seed_frontier(&mut self) -> Result<(), RouteError> {
        self.frontier.seen.clear();
        self.frontier.queue.clear();
        let start = self.start;
        for dir in DIRECTIONS {
            if let Some(cost) = land_cost(self.terrain.strip(start, dir)?, start[1]) {
                self.push(Node {
                    state: State {
                        pos: start,
                        dir,
                        grades: Grades::level(Band(start[1], start[1])),
                    },
                    parent: None,
                    length: 0,
                    cost,
                })?;
            }
        }
        Ok(())
    }

    fn expand(&mut self, id: usize, pass: Pass) -> Result<(), RouteError> {
        let node = self.nodes[id];
        let dir = node.state.dir;
        let can_turn = pass.can_turn(node.state, self.start, self.goal);
        for next in DIRECTIONS {
            let turn = next != dir;
            if turn && (!can_turn || node.parent.is_none() || next == [-dir[0], -dir[1]]) {
                continue;
            }
            let Some(Landing {
                pos,
                steps,
                grades,
                cost,
            }) = self
                .terrain
                .landing(node, next, self.start, self.goal, self.max_length)?
            else {
                continue;
            };
            let cost = node.cost + 10 * steps + 14 * (steps - 1) + 10 * u32::from(turn) + cost;
            self.push(Node {
                state: State {
                    pos,
                    dir: next,
                    grades,
                },
                parent: Some(id),
                length: node.length + steps,
                cost,
            })?;
        }
        Ok(())
    }

    fn push(&mut self, node: Node) -> Result<(), RouteError> {
        let state = node.state;
        // Keep arrivals that add a new height or shorter cooldown. Never
        // combine heights from different parents when extending a path.
        let mask = state.grades.mask();
        let seen = self
            .frontier
            .seen
            .entry((xz(state.pos), state.dir))
            .or_default();
        if *seen & mask == mask {
            return Ok(());
        }
        *seen |= mask;
        let id = self.nodes.len();
        if id == MAX_NODES {
            return Err(RouteError::NodeBudget);
        }
        let remaining = distance(state.pos, self.goal);
        // Favor progress on long connections. The seed only breaks equal scores.
        let score = node.cost + 18 * remaining;
        let tie = (self.seed ^ id as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.frontier
            .queue
            .push(Reverse((score, remaining, tie, id)));
        self.nodes.push(node);
        Ok(())
    }
}
