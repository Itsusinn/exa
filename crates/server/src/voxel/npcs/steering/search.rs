//! Allocate the shared tick budget, then apply each admitted search immediately.
use super::*;
use crate::voxel::navigation::{find_path, Failure, MAX_EXPANSIONS};

const REQUESTS: usize = 4;
const EXPANSIONS: usize = 480;

#[derive(Default)]
struct Budget {
    requests: usize,
    expanded: usize,
}

impl Budget {
    fn available(&self) -> bool {
        // Reserve a full search. Repeated partial searches could starve an
        // expensive route at the end of the queue.
        self.requests < REQUESTS && self.expanded + MAX_EXPANSIONS <= EXPANSIONS
    }

    fn charge(&mut self, expanded: usize) {
        self.requests += 1;
        self.expanded += expanded;
    }
}

impl Npcs {
    pub(in crate::voxel::npcs) fn plan(
        &mut self,
        mut requests: Vec<(u64, usize)>,
        moves: &mut [(u32, Entity, PlayerInput)],
        grid: &Grid,
        tick: u64,
    ) {
        // The move index breaks ties by network ID. Outer actors keep their
        // place between scheduled steps.
        requests.sort_unstable();
        let mut budget = Budget::default();
        #[cfg(test)]
        {
            self.routes = Stats {
                deferred: requests.len(),
                ..Default::default()
            };
        }
        for (_, i) in requests {
            if !budget.available() {
                break;
            }
            let (_, handle, input) = &mut moves[i];
            let (npc, steering) = self
                .world
                .query_one_mut::<(&Npc, &mut Steering)>(*handle)
                .expect("scheduled NPC");
            let plan = steering.plan.as_mut().expect("waiting NPC has a plan");
            let search = find_path(grid, npc.body.position, plan.goal, MAX_EXPANSIONS);
            budget.charge(search.work.expanded);
            #[cfg(test)]
            {
                self.routes.requests = budget.requests;
                self.routes.deferred -= 1;
                self.routes.expanded = budget.expanded;
                self.routes.replans += usize::from(steering.searched);
                steering.searched = true;
                if let Err(failure) = search.route {
                    self.routes.failures[failure as usize] += 1;
                }
            }
            if let Some(step) = plan.apply_search(npc, grid, tick, search.route) {
                *input = step;
            }
        }
    }
}

impl Plan {
    fn apply_search(
        &mut self,
        npc: &Npc,
        grid: &Grid,
        tick: u64,
        result: Result<Vec<Feet>, Failure>,
    ) -> Option<PlayerInput> {
        let delay = match result {
            Ok(mut points) => {
                points.reverse();
                let mut route = Route {
                    from: npc.body.position,
                    points,
                };
                if let Some(to) = route.next(npc.body, grid) {
                    self.state = State::Following(route);
                    return Some(self.advance(npc, to));
                }
                8
            }
            Err(Failure::InvalidEndpoint) => 12,
            Err(Failure::NoRoute) => 24,
            Err(Failure::Exhausted | Failure::OutOfRange) => 45,
        };
        self.state = State::Retry(tick + delay);
        None
    }
}

#[cfg(test)]
#[derive(Default, Debug)]
pub(in crate::voxel::npcs) struct Stats {
    pub requests: usize,
    pub expanded: usize,
    pub replans: usize,
    pub failures: [usize; 4],
    pub deferred: usize,
}

#[cfg(test)]
impl Stats {
    pub fn record(&mut self, step: &Self) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_failed_search_waits_until_its_exact_retry_tick() {
        let start = [4.5, 10., 4.5];
        let point = [8.5, 10., 4.5];
        let grid = Grid::unknown();
        let npc = Npc::zombie(1, [0; 16], start);
        let intent = Intent::Investigate {
            token: Arc::new(()),
            point,
        };
        for (result, delay) in [
            (Ok(vec![]), 8),
            (Ok(vec![point]), 8),
            (Err(Failure::InvalidEndpoint), 12),
            (Err(Failure::NoRoute), 24),
            (Err(Failure::Exhausted), 45),
            (Err(Failure::OutOfRange), 45),
        ] {
            let mut steering = Steering::default();
            steering.prepare(&npc, &intent, &grid, 10);
            assert_eq!(steering.waiting(), Some(10));
            let plan = steering.plan.as_mut().unwrap();
            assert!(plan.apply_search(&npc, &grid, 10, result).is_none());
            for tick in 11..10 + delay {
                assert_eq!(steering.prepare(&npc, &intent, &grid, tick).forward, 0.);
                assert_eq!(steering.waiting(), None);
            }
            steering.prepare(&npc, &intent, &grid, 10 + delay);
            assert_eq!(steering.waiting(), Some(10 + delay));
        }
    }
}
