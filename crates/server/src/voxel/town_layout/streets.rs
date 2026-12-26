//! Select a through street and independently try both banks of junctions.

use super::{offset, point, Draw, Road, TownExit, Xz, FACING};

#[derive(Default)]
pub(super) struct StreetPlan {
    pub(super) roads: Road,
    pub(super) exits: Vec<TownExit>,
    pub(super) streets: Vec<Street>,
}

pub(super) fn plan_streets(
    center: Xz,
    radius: i32,
    rng: &mut Draw,
    ground: &mut impl FnMut(Xz) -> Option<i32>,
) -> Option<StreetPlan> {
    let mut plan = StreetPlan::default();
    let first = rng.below(4) as usize;
    let trunk = [first, (first + 1) % 4]
        .map(|turn| Street {
            start: offset(center, FACING[turn], -radius),
            turn,
            length: 2 * radius + 1,
        })
        .into_iter()
        .find(|&street| plan.try_add(street, ground))?;

    for turn in trunk.sides() {
        let (branches, mut remaining) = trunk.branches(center, radius, turn, rng);
        for branch in branches {
            if plan.try_add(branch, ground) {
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
            }
        }
    }
    (plan.streets.len() > 1).then_some(plan)
}

impl StreetPlan {
    fn try_add(&mut self, street: Street, ground: &mut impl FnMut(Xz) -> Option<i32>) -> bool {
        let Some(strip) = street.grade(&self.roads, ground) else {
            return false;
        };
        self.roads.extend(strip);
        if self.streets.is_empty() {
            // Only the through street has an exit at its start.
            self.exits.push(street.exit(&self.roads, false));
        }
        self.exits.push(street.exit(&self.roads, true));
        self.streets.push(street);
        true
    }
}

#[derive(Clone, Copy)]
pub(super) struct Street {
    start: Xz,
    turn: usize,
    pub(super) length: i32,
}

impl Street {
    pub(super) fn at(self, distance: i32) -> Xz {
        offset(self.start, FACING[self.turn], distance)
    }

    pub(super) fn sides(self) -> [usize; 2] {
        [(self.turn + 1) % 4, (self.turn + 3) % 4]
    }

    // Draw sockets and quota per bank, so T-junctions and crossings can coexist.
    fn branches(self, center: Xz, radius: i32, turn: usize, rng: &mut Draw) -> ([Self; 3], u64) {
        let mut sockets = [
            -18 - rng.below((radius - 32) as u64) as i32,
            rng.below(7) as i32 - 3,
            18 + rng.below((radius - 32) as u64) as i32,
        ];
        rng.shuffle(&mut sockets);
        let branches = sockets.map(|along| {
            let junction = offset(center, FACING[self.turn], along);
            Self {
                start: offset(junction, FACING[turn], 2),
                turn,
                length: radius - 1,
            }
        });
        (branches, 1 + rng.below(2))
    }

    // Stage a whole strip before accepting it. A branch begins just beyond
    // the trunk's outer lane; all three touching pairs must be traversable.
    fn grade(
        self,
        roads: &Road,
        ground: &mut impl FnMut(Xz) -> Option<i32>,
    ) -> Option<Vec<(Xz, i32)>> {
        let mut strip = Vec::with_capacity(self.length as usize * 3);
        let mut profile = Vec::<i32>::with_capacity(self.length as usize);
        for d in 0..self.length {
            let mid = self.at(d);
            let y = ground(mid)?;
            // Permit single steps but not a sustained staircase.
            if profile.last().is_some_and(|prev| y.abs_diff(*prev) > 1)
                || (d >= 6 && y.abs_diff(profile[d as usize - 6]) > 2)
            {
                return None;
            }
            profile.push(y);
            for lane in -1..=1 {
                let p = offset(mid, FACING[(self.turn + 1) % 4], lane);
                if roads.contains_key(&p) || (lane != 0 && y.abs_diff(ground(p)?) > 1) {
                    return None;
                }
                if d == 0 && !roads.is_empty() {
                    let join = offset(p, FACING[self.turn], -1);
                    if y.abs_diff(*roads.get(&join)?) > 1 {
                        return None;
                    }
                }
                strip.push((p, y));
            }
        }
        Some(strip)
    }

    fn exit(self, roads: &Road, forward: bool) -> TownExit {
        let p = self.at(if forward { self.length - 1 } else { 0 });
        TownExit {
            at: point(p, roads[&p]),
            outward: FACING[if forward {
                self.turn
            } else {
                (self.turn + 2) % 4
            }],
        }
    }
}
