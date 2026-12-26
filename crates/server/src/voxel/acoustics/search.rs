//! One bucketed Dijkstra search for all unresolved listeners.

use super::{distance, Cell, Exhausted, Propagation, Samples, MAX_STRENGTH};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    New,
    Target,
    Seen,
}

struct SearchSpace {
    corner: Cell,
    side: i32,
    marks: Vec<Mark>,
    target_min: Cell,
    target_max: Cell,
}

impl SearchSpace {
    fn new(origin: Cell, power: u8, targets: &[Cell]) -> Self {
        let radius = i32::from(power) - 1;
        let side = 2 * radius + 1;
        // At most 41³ bytes, allocated only after a direct probe failed.
        let mut space = Self {
            corner: origin.map(|v| v - radius),
            side,
            marks: vec![Mark::New; (side * side * side) as usize],
            target_min: targets[0],
            target_max: targets[0],
        };
        for &target in targets {
            *space.mark(target) = Mark::Target;
            for (i, v) in target.into_iter().enumerate() {
                space.target_min[i] = space.target_min[i].min(v);
                space.target_max[i] = space.target_max[i].max(v);
            }
        }
        *space.mark(origin) = Mark::Seen;
        space
    }

    fn mark(&mut self, p: Cell) -> &mut Mark {
        let [x, y, z] = std::array::from_fn(|i| p[i] - self.corner[i]);
        let index = x + self.side * (y + self.side * z);
        &mut self.marks[index as usize]
    }

    // Entering a cell costs the same from all faces. The strongest
    // predecessor visits first, so even pruned and unknown cells stay seen.
    fn discover(&mut self, p: Cell, available: u8) -> Option<Mark> {
        let previous = std::mem::replace(self.mark(p), Mark::Seen);
        if previous == Mark::Seen {
            return None;
        }
        // Distance to the initial target box bounds every remaining path.
        let closest = std::array::from_fn(|i| p[i].clamp(self.target_min[i], self.target_max[i]));
        (distance(p, closest) < u32::from(available)).then_some(previous)
    }
}

fn neighbours(p: Cell) -> impl Iterator<Item = Cell> {
    // The face order and LIFO ties determine partial results at the read limit.
    [(0, -1), (0, 1), (1, -1), (1, 1), (2, -1), (2, 1)]
        .into_iter()
        .map(move |(axis, step)| {
            let mut q = p;
            q[axis] += step;
            q
        })
}

impl Propagation {
    pub(super) fn spread(
        &mut self,
        samples: &mut Samples<'_>,
        origin: Cell,
        power: u8,
        targets: &[Cell],
    ) -> Result<(), Exhausted> {
        let mut space = SearchSpace::new(origin, power, targets);
        let mut missing = targets.len();
        let mut buckets: [Vec<Cell>; MAX_STRENGTH as usize + 1] =
            std::array::from_fn(|_| Vec::new());
        buckets[power as usize].push(origin);
        #[cfg(test)]
        let mut queued = 1;
        #[cfg(test)]
        {
            self.peak_queue = 1;
        }

        // Each step costs at least one. Only levels >= 2 expand, keeping
        // even the last neighbours inside the cube and pushes <= MAX_CELLS.
        for level in (2..=power).rev() {
            let available = level - 1;
            while let Some(p) = buckets[level as usize].pop() {
                #[cfg(test)]
                {
                    queued -= 1;
                }
                for q in neighbours(p) {
                    let Some(mark) = space.discover(q, available) else {
                        continue;
                    };
                    let value = available.saturating_sub(samples.read(q)?);
                    if value == 0 {
                        continue;
                    }
                    if mark == Mark::Target {
                        self.arrivals.push((q, value));
                        missing -= 1;
                        if missing == 0 {
                            return Ok(());
                        }
                    }
                    if value > 1 {
                        buckets[value as usize].push(q);
                        #[cfg(test)]
                        {
                            queued += 1;
                            self.peak_queue = self.peak_queue.max(queued);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
