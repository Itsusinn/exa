//! Derived steering for scheduled zombies. No player lookup or world writes.
use super::*;
use crate::voxel::navigation::{segment_clear, Goal};
use std::sync::Arc;

mod search;
#[cfg(test)]
pub(super) use search::Stats;
#[cfg(test)]
mod tests;

type Feet = [f32; 3];

#[derive(Default)]
pub(super) struct Steering {
    plan: Option<Plan>,
    #[cfg(test)]
    pub(super) searched: bool,
}

struct Plan {
    token: Arc<()>,
    goal: Goal,
    last: u64,
    state: State,
    motion: Motion,
    stalled: u8,
}

enum State {
    Direct,
    Waiting(u64),
    Following(Route),
    Retry(u64),
}

// Yielding suspends a route without discarding it.
enum Motion {
    Ready,
    Advancing { point: Feet, distance: f32 },
    Yielding(u64),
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
        match self.plan.as_ref()?.state {
            State::Waiting(since) => Some(since),
            _ => None,
        }
    }

    pub(super) fn prepare(
        &mut self,
        npc: &Npc,
        intent: &Intent,
        grid: &Grid,
        tick: u64,
    ) -> PlayerInput {
        let (token, goal) = match intent {
            Intent::Idle => {
                *self = Self::default();
                return face(npc, npc.body.position);
            }
            Intent::Visible {
                point,
                pursuit: Pursuit::InReach,
                ..
            } => {
                *self = Self::default();
                return face(npc, *point);
            }
            Intent::Visible { token, point, .. } => (token, Goal::Approach(*point)),
            Intent::Investigate { token, point } => (token, Goal::At(*point)),
        };
        if self
            .plan
            .as_ref()
            .is_some_and(|plan| !plan.matches(token, goal, tick))
        {
            *self = Self::default();
        }
        let plan = self.plan.get_or_insert_with(|| Plan {
            token: token.clone(),
            goal,
            last: tick,
            state: State::Direct,
            motion: Motion::Ready,
            stalled: 0,
        });
        plan.step(npc, goal, grid, tick)
    }
}

impl Plan {
    fn matches(&self, token: &Arc<()>, goal: Goal, tick: u64) -> bool {
        tick - self.last <= PERIOD
            && Arc::ptr_eq(&self.token, token)
            && match (self.goal, goal) {
                (Goal::Approach(p), Goal::Approach(q)) => distance(p, q) < 0.75,
                // At a corner visibility may toggle while recentering.
                (Goal::At(p) | Goal::Approach(p), Goal::At(q))
                | (Goal::At(p), Goal::Approach(q)) => p == q,
            }
    }

    fn advance(&mut self, npc: &Npc, point: Feet) -> PlayerInput {
        let mut input = face(npc, point);
        let distance = horizontal(npc.body.position, point);
        if distance >= 0.03 {
            input.forward = 0.32;
            self.motion = Motion::Advancing { point, distance };
        }
        input
    }

    fn observe_progress(&mut self, npc: &Npc, tick: u64) {
        let Motion::Advancing { point, distance } = self.motion else {
            return;
        };
        self.motion = Motion::Ready;
        if horizontal(npc.body.position, point) >= distance - 0.005 {
            self.stalled += 1;
            if self.stalled >= 6 {
                self.stalled = 0;
                self.motion = Motion::Yielding(tick + 8 + u64::from(npc.actor.id % 7));
            }
        } else {
            self.stalled = 0;
        }
    }

    fn step(&mut self, npc: &Npc, goal: Goal, grid: &Grid, tick: u64) -> PlayerInput {
        self.last = tick;
        let (Goal::Approach(point) | Goal::At(point)) = goal;
        self.observe_progress(npc, tick);
        let resumed = match self.motion {
            Motion::Yielding(until) if tick < until => return face(npc, point),
            Motion::Yielding(_) => {
                self.motion = Motion::Ready;
                true
            }
            _ => false,
        };

        // Keep the planned goal while following or cooling down so small
        // movements accumulate toward the retarget threshold.
        match &mut self.state {
            State::Retry(until) if tick < *until => return face(npc, point),
            State::Following(route) => {
                if let Some(to) = route.next(npc.body, grid) {
                    return self.advance(npc, to);
                }
            }
            _ => {}
        }

        self.goal = goal;
        let body = npc.body;
        if body.velocity[1].abs() > 0.01 && !body.grounded {
            self.state = State::Direct;
        } else if !resumed && direct(grid, body.position, point) {
            self.state = State::Direct;
            return self.advance(npc, point);
        } else if !matches!(self.state, State::Waiting(_)) {
            // Refresh the pending goal without losing continuous wait time.
            self.state = State::Waiting(tick);
        }
        face(npc, point)
    }
}
