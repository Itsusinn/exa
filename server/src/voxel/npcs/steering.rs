//! Derived steering for scheduled zombies. No player lookup or world writes.
use super::*;
use crate::voxel::navigation::{find_path, segment_clear, Failure, Goal, MAX_EXPANSIONS};
use std::sync::Arc;

type Feet = [f32; 3];
const REQUESTS: usize = 4;
// Reserve a complete search even for the last admission. Don't starve
// expensive routes by repeatedly handing them only the tail of a budget.
const EXPANSIONS: usize = MAX_EXPANSIONS + 96;

#[derive(Default)]
pub(super) struct Steering {
    target: Option<(Arc<()>, Goal)>,
    last: u64,
    state: State,
    progress: Option<(Feet, f32)>,
    stalled: u8,
    yield_until: u64,
    #[cfg(test)]
    pub(super) searched: bool,
}

#[derive(Default)]
enum State {
    #[default]
    Direct,
    Waiting(u64),
    Following(Route),
    Retry(u64),
}

struct Route {
    from: Feet,
    // Reversed so advancing a waypoint doesn't shift the remaining path.
    points: Vec<Feet>,
}

fn horizontal(a: Feet, b: Feet) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

impl Route {
    fn next(&mut self, body: Body, grid: &Grid) -> Option<Feet> {
        let p = body.position;
        while let Some(&to) = self.points.last() {
            if horizontal(p, to) < 0.03 && body.grounded && (p[1] - to[1]).abs() < 0.02 {
                self.from = self.points.pop().unwrap();
                continue;
            }
            // A collision can slide the actor away from the validated sweep.
            // Preserve the planned source through lifts and airborne descents.
            let off = |i: usize, margin: f32| {
                p[i] < self.from[i].min(to[i]) - margin || p[i] > self.from[i].max(to[i]) + margin
            };
            if off(0, 0.08) || off(2, 0.08) || off(1, 0.05) || !segment_clear(grid, self.from, to) {
                return None;
            }
            return Some(to);
        }
        None
    }
}

// Only take a short, flat step over known solid ground. Check both axes
// even on diagonals. Treads and uncertain edges go through the walking graph.
fn direct(grid: &Grid, [x, y, z]: Feet, target: Feet) -> bool {
    let level = y.round();
    let d = horizontal([x, y, z], target);
    // The last metres of an At route can end off-centre on a half tread.
    // Check both footprints against that same supporting face.
    if (y - level).abs() > 0.48 && (0.03..0.8).contains(&d) {
        let centre = [
            target[0].floor() + 0.5,
            (y * 2.).round() * 0.5,
            target[2].floor() + 0.5,
        ];
        return segment_clear(grid, [x, y, z], centre) && segment_clear(grid, target, centre);
    }
    if (y - level).abs() > 0.02 || d < 0.03 || (d < 0.5 && (target[1] - level).abs() > 0.25) {
        return false;
    }
    // See the next tread before walking past the centre and having to
    // reverse to mount it. Stay within the shared box width.
    let scale = (0.55 / d).min(1.);
    let tx = x + (target[0] - x) * scale;
    let tz = z + (target[2] - z) * scale;
    for i in x.min(tx).floor() as i32..=x.max(tx).floor() as i32 {
        for k in z.min(tz).floor() as i32..=z.max(tz).floor() as i32 {
            let b = grid.get([i, level as i32 - 1, k]);
            if !valid_block(b) || matches!(b, AIR | WATER) || block_parts(b).is_some() {
                return false;
            }
        }
    }
    !exa_simulation::overlaps_grid([tx, level, tz], grid)
}

fn face(npc: &Npc, point: Feet) -> PlayerInput {
    let [x, _, z] = npc.body.position;
    PlayerInput {
        yaw: if point[0] == x && point[2] == z {
            npc.actor.yaw
        } else {
            (point[0] - x).atan2(z - point[2])
        },
        ..Default::default()
    }
}

impl Steering {
    pub(super) fn waiting(&self) -> Option<u64> {
        match self.state {
            State::Waiting(t) => Some(t),
            _ => None,
        }
    }

    fn advance(&mut self, npc: &Npc, point: Feet) -> PlayerInput {
        let mut input = face(npc, point);
        let d = horizontal(npc.body.position, point);
        if d >= 0.03 {
            input.forward = 0.32;
            self.progress = Some((point, d));
        }
        input
    }

    pub(super) fn prepare(
        &mut self,
        npc: &Npc,
        intent: &Intent,
        grid: &Grid,
        tick: u64,
    ) -> PlayerInput {
        let body = npc.body;
        let (token, goal, point) = match intent {
            Intent::Idle => {
                *self = Self::default();
                return face(npc, body.position);
            }
            Intent::Visible {
                point,
                pursuit: Pursuit::InReach,
                ..
            } => {
                *self = Self::default();
                return face(npc, *point);
            }
            Intent::Visible { token, point, .. } => (token, Goal::Approach(*point), *point),
            Intent::Investigate { token, point } => (token, Goal::At(*point), *point),
        };
        let stop = face(npc, point);
        // Remember the planned goal, not the last frame's position: small
        // movements must eventually add up to a retarget. Never carry a route
        // across a body change or a gap longer than the outer period. At a
        // corner, visibility can toggle while recentering. Reuse a segment
        // only if the new observation still names the very same point.
        let same = tick - self.last <= PERIOD
            && self.target.as_ref().is_some_and(|(old, prev)| {
                Arc::ptr_eq(old, token)
                    && match (prev, goal) {
                        (Goal::Approach(p), Goal::Approach(q)) => distance(*p, q) < 0.75,
                        (Goal::At(p) | Goal::Approach(p), Goal::At(q))
                        | (Goal::At(p), Goal::Approach(q)) => *p == q,
                    }
            });
        if !same {
            *self = Self::default();
        }
        self.last = tick;
        if let Some((previous, d)) = self.progress.take() {
            if horizontal(body.position, previous) >= d - 0.005 {
                self.stalled += 1;
                if self.stalled >= 6 {
                    // A temporary occupant isn't a terrain edit. Yield for
                    // staggered intervals, then retry from the actual feet.
                    self.stalled = 0;
                    self.yield_until = tick + 8 + u64::from(npc.actor.id % 7);
                }
            } else {
                self.stalled = 0;
            }
        }
        if tick < self.yield_until {
            return stop;
        }
        let retry_stall = std::mem::take(&mut self.yield_until) != 0;
        match &mut self.state {
            State::Retry(until) if tick < *until => return stop,
            State::Following(route) => {
                if let Some(to) = route.next(body, grid) {
                    return self.advance(npc, to);
                }
                self.state = State::Direct;
            }
            _ => {}
        }
        self.target = Some((token.clone(), goal));
        if body.velocity[1].abs() > 0.01 && !body.grounded {
            self.state = State::Direct;
            return stop;
        }
        if !retry_stall && direct(grid, body.position, point) {
            self.state = State::Direct;
            return self.advance(npc, point);
        }
        if self.waiting().is_none() {
            self.state = State::Waiting(tick);
        }
        stop
    }
}

#[cfg(test)]
#[derive(Default, Debug)]
pub(super) struct Stats {
    pub(super) requests: usize,
    pub(super) expanded: usize,
    pub(super) replans: usize,
    pub(super) failures: [usize; 4],
    pub(super) deferred: usize,
}

#[cfg(test)]
impl Stats {
    pub(super) fn record(&mut self, step: &Self) {
        assert!(step.requests <= REQUESTS && step.expanded <= EXPANSIONS);
        self.requests += step.requests;
        self.expanded += step.expanded;
        self.deferred += step.deferred;
        self.replans += step.replans;
        for (n, count) in self.failures.iter_mut().zip(step.failures) {
            *n += count;
        }
    }
}

impl Npcs {
    pub(super) fn plan(
        &mut self,
        mut requests: Vec<(u64, usize)>,
        moves: &mut [(u32, Entity, PlayerInput)],
        grid: &Grid,
        tick: u64,
    ) {
        // Oldest continuously waiting request first. The index breaks ties
        // by network ID. Outer actors keep their place between scheduled steps.
        requests.sort_unstable();
        let mut expanded = 0;
        #[cfg(test)]
        {
            self.routes = Stats {
                deferred: requests.len(),
                ..Default::default()
            };
        }
        for (_, i) in requests.into_iter().take(REQUESTS) {
            if expanded + MAX_EXPANSIONS > EXPANSIONS {
                break;
            }
            let (_, handle, input) = &mut moves[i];
            let (npc, s) = self
                .world
                .query_one_mut::<(&Npc, &mut Steering)>(*handle)
                .unwrap();
            let goal = s.target.as_ref().unwrap().1;
            let from = npc.body.position;
            let search = find_path(grid, from, goal, MAX_EXPANSIONS);
            expanded += search.work.expanded;
            #[cfg(test)]
            {
                self.routes.requests += 1;
                self.routes.deferred -= 1;
                self.routes.expanded = expanded;
                self.routes.replans += usize::from(s.searched);
                s.searched = true;
                if let Err(failure) = search.route {
                    self.routes.failures[failure as usize] += 1;
                }
            }
            match search.route {
                Ok(mut points) => {
                    points.reverse();
                    let mut route = Route { from, points };
                    if let Some(to) = route.next(npc.body, grid) {
                        *input = s.advance(npc, to);
                        s.state = State::Following(route);
                    } else {
                        s.state = State::Retry(tick + 8);
                    }
                }
                Err(reason) => {
                    let delay = match reason {
                        Failure::InvalidEndpoint => 12,
                        Failure::NoRoute => 24,
                        Failure::Exhausted | Failure::OutOfRange => 45,
                    };
                    s.state = State::Retry(tick + delay);
                }
            }
        }
    }
}
