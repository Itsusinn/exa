//! Bounded, directed, weighted A* for a single pair of town exits.
//! Plan against the same immutable terrain and reservations for near and far
//! generation. Clip only the finished footprint, never the search or its input.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap};

type Xz = [i32; 2];
type Point = [i32; 3];
const DIRECTIONS: [Xz; 4] = [[1, 0], [0, 1], [-1, 0], [0, -1]];
pub(crate) const MAX_DISTANCE: u32 = 864;
pub(crate) const MAX_DETOUR: u32 = 160;
const MAX_NODES: usize = 24_576; // shared by both passes, including queued nodes
const MAX_SAMPLES: usize = 16_384;
const MAX_SPAN: u32 = 12;
pub(crate) const EARTHWORK: u32 = 2;
const TURN_STRIDE: i32 = 5;
const EXIT_RADIUS: u32 = 8;

/// Pass WORLD_LIMIT and WORLD_HEIGHT. X/Z are in [-limit, limit).
#[derive(Clone, Copy)]
pub(crate) struct RoadBounds {
    pub limit: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RoadSurface {
    Land(i32),  // solid ground Y
    Water(i32), // top water/ice Y, not the bed
    Blocked,    // protected, unsupported or unavailable
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RouteError {
    InvalidEndpoint,
    TooFar,
    NodeBudget,
    SampleBudget,
    NoRoute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RoadTile {
    pub pos: Point, // solid road block, including on a bridge
    pub bridge: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RoadStep {
    pub center: RoadTile,
    /// Change from the preceding step in canonical order. Zero at the start.
    pub rise: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RoadRoute {
    pub centerline: Vec<RoadStep>,
    tiles: Vec<RoadTile>,
}

impl RoadRoute {
    /// Unique footprint in ascending (x, z) order, including all corners.
    pub(crate) fn footprint(&self) -> &[RoadTile] {
        &self.tiles
    }

    pub fn riser(&self, pos: Point) -> Option<u8> {
        riser(pos, |p| {
            self.tiles
                .binary_search_by_key(&p, |t| xz(t.pos))
                .ok()
                .map(|i| self.tiles[i].pos[1])
        })
    }

    #[cfg(test)]
    /// Includes shoulders even where the centerline lies in another column.
    pub fn in_column(&self, column: Xz) -> impl Iterator<Item = RoadTile> + '_ {
        self.footprint().iter().copied().filter(move |tile| {
            let [x, _, z] = tile.pos;
            [x.div_euclid(16), z.div_euclid(16)] == column
        })
    }
}

pub(super) fn riser([x, y, z]: Point, height: impl Fn(Xz) -> Option<i32>) -> Option<u8> {
    let mut result = None;
    for (i, [dx, dz]) in [[0, 1], [-1, 0], [0, -1], [1, 0]].into_iter().enumerate() {
        if height([x + dx, z + dz]) == Some(y + 1) {
            if result.is_some() {
                return Some(exa_protocol::ROAD_LANDING);
            }
            result = Some(exa_protocol::ROAD_STEP + i as u8);
        }
    }
    result
}

fn xz([x, _, z]: Point) -> Xz {
    [x, z]
}

fn distance(a: Point, b: Point) -> u32 {
    a[0].abs_diff(b[0]).saturating_add(a[2].abs_diff(b[2]))
}

impl RoadBounds {
    fn contains(self, [x, z]: Xz) -> bool {
        (-self.limit..self.limit).contains(&x) && (-self.limit..self.limit).contains(&z)
    }

    fn road_y(self, y: i32) -> bool {
        (1..self.height - 3).contains(&y) // bedrock and three blocks of headroom
    }
}

struct Terrain<F> {
    bounds: RoadBounds,
    sample: F,
    cache: HashMap<Xz, RoadSurface>,
}

struct Landing {
    pos: Point,
    steps: u32,
    grades: Grades,
    cost: u32,
}

impl<F: FnMut(i32, i32) -> RoadSurface> Terrain<F> {
    fn get(&mut self, p: Xz) -> Result<RoadSurface, RouteError> {
        if !self.bounds.contains(p) {
            return Ok(RoadSurface::Blocked);
        }
        if let Some(&s) = self.cache.get(&p) {
            return Ok(s);
        }
        if self.cache.len() == MAX_SAMPLES {
            return Err(RouteError::SampleBudget);
        }
        let s = match (self.sample)(p[0], p[1]) {
            RoadSurface::Land(y) | RoadSurface::Water(y)
                if !(1..self.bounds.height).contains(&y) =>
            {
                RoadSurface::Blocked
            }
            s => s,
        };
        self.cache.insert(p, s);
        Ok(s)
    }

    fn strip(&mut self, [x, _, z]: Point, [dx, dz]: Xz) -> Result<[RoadSurface; 3], RouteError> {
        Ok([
            self.get([x - dz, z + dx])?,
            self.get([x, z])?,
            self.get([x + dz, z - dx])?,
        ])
    }

    fn corner(&mut self, [x, y, z]: Point, mut band: Band) -> Result<Band, RouteError> {
        for dx in -1..=1 {
            band = band.fit(self.strip([x + dx, y, z], [1, 0])?, false);
        }
        Ok(band)
    }

    // A wet crossing is one atomic edge between two full-width dry strips.
    // A mixed strip on an uneven shoreline counts toward the entire span.
    fn landing(
        &mut self,
        node: Node,
        dir @ [dx, dz]: Xz,
        start: Point,
        goal: Point,
        max_length: u32,
    ) -> Result<Option<Landing>, RouteError> {
        let mut pos = node.state.pos;
        let turn = dir != node.state.dir;
        let grades = node.state.grades;
        let mut level = if turn {
            self.corner(pos, grades.one)?
        } else {
            grades.all
        };
        if !level.valid() {
            return Ok(None);
        }
        for steps in 1..=MAX_SPAN + 1 {
            pos[0] += dx;
            pos[2] += dz;
            if node.length + steps + distance(pos, goal) > max_length || xz(pos) == xz(start) {
                break;
            }
            let strip = self.strip(pos, dir)?;
            if strip.iter().any(|s| matches!(s, RoadSurface::Water(_))) {
                level = level.fit(strip, true);
                if turn || xz(pos) == xz(goal) || !level.valid() {
                    break;
                }
                continue;
            }
            let mut band = Band(1, self.bounds.height - 4).fit(strip, false);
            if xz(pos) == xz(goal) {
                band = band.intersect(Band(goal[1], goal[1]));
            }
            let next = if turn || steps > 1 {
                Grades::level(level.intersect(band))
            } else {
                grades.advance(band)
            };
            if !next.all.valid() {
                break;
            }
            let RoadSurface::Land(h) = strip[1] else {
                break;
            };
            // Y is only a cost estimate until we choose the complete profile
            // backwards from the fixed destination height.
            let prior = pos[1];
            pos[1] = h.clamp(next.all.0, next.all.1);
            let Some(work) = land_cost(strip, pos[1]) else {
                break;
            };
            let cost = work + prior.abs_diff(pos[1]) * 5;
            return Ok(Some(Landing {
                pos,
                steps,
                grades: next,
                cost,
            }));
        }
        Ok(None)
    }
}

fn land_cost(strip: [RoadSurface; 3], y: i32) -> Option<u32> {
    strip.into_iter().try_fold(0, |sum, s| match s {
        RoadSurface::Land(h) if y.abs_diff(h) <= EARTHWORK => Some(sum + y.abs_diff(h)),
        _ => None,
    })
}

#[derive(Clone, Copy)]
struct Band(i32, i32);

impl Band {
    fn valid(self) -> bool {
        self.0 <= self.1
    }

    fn intersect(self, other: Self) -> Self {
        Self(self.0.max(other.0), self.1.min(other.1))
    }

    fn fit(mut self, strip: [RoadSurface; 3], bridge: bool) -> Self {
        for s in strip {
            let band = match s {
                RoadSurface::Land(h) => {
                    Self(h - EARTHWORK as i32, h.saturating_add(EARTHWORK as i32))
                }
                RoadSurface::Water(h) if bridge => Self(h + 1, h.saturating_add(3)),
                _ => return Self(1, 0),
            };
            self = self.intersect(band);
        }
        self
    }
}

// Heights reachable along this exact path after at least 0, 1, or 2 flat
// steps. Nested intervals stay contiguous: only "two" can grow by one, and
// it is a subset of "all". No separate search nodes per height or cooldown.
#[derive(Clone, Copy)]
struct Grades {
    all: Band,
    one: Band,
    two: Band,
}

impl Grades {
    fn level(band: Band) -> Self {
        Self {
            all: band,
            one: band,
            two: band,
        }
    }

    fn advance(self, band: Band) -> Self {
        let mut reach = self.all;
        if self.two.valid() {
            reach.0 = reach.0.min(self.two.0 - 1);
            reach.1 = reach.1.max(self.two.1 + 1);
        }
        Self {
            all: reach.intersect(band),
            one: self.all.intersect(band),
            two: self.one.intersect(band),
        }
    }

    // On the same strip all possible surfaces are within ±EARTHWORK of
    // the same ground height. Modulo the width gives a unique bit per Y.
    fn mask(self) -> u16 {
        const WIDTH: i32 = 2 * EARTHWORK as i32 + 1;
        const { assert!(3 * WIDTH <= u16::BITS as i32) };
        let mut mask = 0_u16;
        for band in [self.all, self.one, self.two] {
            mask <<= WIDTH;
            for y in band.0..=band.1 {
                mask |= 1 << y.rem_euclid(WIDTH);
            }
        }
        mask
    }
}

#[derive(Clone, Copy)]
struct State {
    pos: Point,
    dir: Xz,
    grades: Grades,
}

#[derive(Clone, Copy)]
struct Node {
    state: State,
    parent: Option<usize>,
    length: u32,
    cost: u32,
}

#[derive(Default)]
struct Frontier {
    nodes: Vec<Node>,
    // Membership only. Neither hash map determines traversal order.
    seen: HashMap<(Xz, Xz), u16>,
    queue: BinaryHeap<Reverse<(u32, u32, u64, usize)>>,
}

impl Frontier {
    fn push(&mut self, node: Node, goal: Point, seed: u64) -> Result<(), RouteError> {
        let state = node.state;
        // Keep arrivals that add a new height or shorter cooldown. Never
        // combine heights from different parents when extending a path.
        let mask = state.grades.mask();
        let seen = self.seen.entry((xz(state.pos), state.dir)).or_default();
        if *seen & mask == mask {
            return Ok(());
        }
        *seen |= mask;
        let id = self.nodes.len();
        if id == MAX_NODES {
            return Err(RouteError::NodeBudget);
        }
        let remaining = distance(state.pos, goal);
        // Favor progress on long connections. The seed only breaks equal scores.
        let score = node.cost + 18 * remaining;
        let tie = (seed ^ id as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.queue.push(Reverse((score, remaining, tie, id)));
        self.nodes.push(node);
        Ok(())
    }
}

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
    if bounds.limit <= 0
        || bounds.height < 5
        || xz(a) == xz(b)
        || [a, b]
            .iter()
            .any(|&p| !bounds.contains(xz(p)) || !bounds.road_y(p[1]))
    {
        return Err(RouteError::InvalidEndpoint);
    }
    let direct = distance(start, goal);
    if direct > MAX_DISTANCE {
        return Err(RouteError::TooFar);
    }
    let mut terrain = Terrain {
        bounds,
        sample,
        cache: HashMap::new(),
    };
    for p in [start, goal] {
        if !matches!(terrain.get(xz(p))?, RoadSurface::Land(h) if h.abs_diff(p[1]) <= EARTHWORK) {
            return Err(RouteError::InvalidEndpoint);
        }
        if land_cost(terrain.strip(p, [1, 0])?, p[1]).is_none()
            && land_cost(terrain.strip(p, [0, 1])?, p[1]).is_none()
        {
            return Err(RouteError::NoRoute);
        }
    }
    let mut open = Frontier::default();
    // Thin out turn candidates on long runs, retaining full resolution
    // near exits and along the target axes. Every step is still checked.
    // Reserve half the nodes and roughly a third of the samples for a
    // retry with unrestricted turns. Keep both node and sample counts.
    for stride in [TURN_STRIDE, 1] {
        open.seen.clear();
        open.queue.clear();
        for dir in DIRECTIONS {
            if let Some(cost) = land_cost(terrain.strip(start, dir)?, start[1]) {
                let state = State {
                    pos: start,
                    dir,
                    grades: Grades::level(Band(start[1], start[1])),
                };
                open.push(
                    Node {
                        state,
                        parent: None,
                        length: 0,
                        cost,
                    },
                    goal,
                    seed,
                )?;
            }
        }
        while let Some(Reverse((_, _, _, id))) = open.queue.pop() {
            if stride > 1
                && (open.nodes.len() >= MAX_NODES / 2 || terrain.cache.len() >= MAX_SAMPLES * 2 / 3)
            {
                break;
            }
            let node = open.nodes[id];
            let State { pos, dir, .. } = node.state;
            if pos == goal {
                if let Some(route) = reconstruct(&open.nodes, id) {
                    return Ok(route);
                }
                continue;
            }
            let axis = if dir[0] != 0 { 0 } else { 2 };
            let can_turn = stride == 1
                || pos[axis].rem_euclid(stride) == 0
                || pos[axis] == goal[axis]
                || distance(pos, start).min(distance(pos, goal)) <= EXIT_RADIUS;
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
                }) = terrain.landing(node, next, start, goal, direct + MAX_DETOUR)?
                else {
                    continue;
                };
                let cost = node.cost + 10 * steps + 14 * (steps - 1) + 10 * u32::from(turn) + cost;
                open.push(
                    Node {
                        state: State {
                            pos,
                            dir: next,
                            grades,
                        },
                        parent: Some(id),
                        length: node.length + steps,
                        cost,
                    },
                    goal,
                    seed,
                )?;
            }
        }
    }
    Err(RouteError::NoRoute)
}

fn reconstruct(nodes: &[Node], mut id: usize) -> Option<RoadRoute> {
    let mut centerline = Vec::with_capacity(nodes[id].length as usize + 1);
    let mut y = nodes[id].state.pos[1];
    // Number of preceding steps that the already chosen suffix needs
    // to be flat. A bridge supplies at least two, a turn requires one
    // more before its pivot, and a new grade requires two.
    let mut need = 0u8;
    loop {
        let node = nodes[id];
        let State { mut pos, dir, .. } = node.state;
        pos[1] = y;
        let mut prev = pos;
        if let Some(parent) = node.parent {
            let prior = nodes[parent].state;
            prev = prior.pos;
            let steps = distance(prev, pos);
            if steps > 1 {
                need = 0;
            } else if prior.dir != dir {
                need = 1;
            } else if need > 0 {
                need -= 1;
            } else {
                let possible = prior.grades;
                let old = [y, y - 1, y + 1]
                    .into_iter()
                    .filter(|&p| {
                        let r = if p == y { possible.all } else { possible.two };
                        (r.0..=r.1).contains(&p)
                    })
                    .min_by_key(|p| p.abs_diff(prev[1]))?;
                if old != y {
                    need = 2;
                }
                y = old;
            }
            prev[1] = y;
        }
        centerline.push(RoadStep {
            center: RoadTile { pos, bridge: false },
            rise: pos[1] - prev[1],
        });
        let Some(parent) = node.parent else { break };
        for _ in 1..distance(prev, pos) {
            pos[0] -= dir[0];
            pos[2] -= dir[1];
            centerline.push(RoadStep {
                center: RoadTile { pos, bridge: true },
                rise: 0,
            });
        }
        id = parent;
    }
    centerline.reverse();

    // Union the checked strips and square corners. Reject conflicting heights
    // or materials on a tight switchback instead of relying on paint order.
    let mut tiles = BTreeMap::new();
    for (i, step) in centerline.iter().enumerate() {
        let before = centerline[i.saturating_sub(1)].center.pos;
        let after = centerline[(i + 1).min(centerline.len() - 1)].center.pos;
        let rx = i32::from(before[2] != after[2]);
        let rz = i32::from(before[0] != after[0]);
        let [x, y, z] = step.center.pos;
        for dx in -rx..=rx {
            for dz in -rz..=rz {
                let pos = [x + dx, y, z + dz];
                let tile = RoadTile {
                    pos,
                    bridge: step.center.bridge,
                };
                if tiles.insert(xz(pos), tile).is_some_and(|old| old != tile) {
                    return None;
                }
            }
        }
    }
    Some(RoadRoute {
        centerline,
        tiles: tiles.into_values().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::RoadSurface::*;
    use super::*;
    use std::collections::BTreeSet;

    const WORLD: RoadBounds = RoadBounds {
        limit: 32_768,
        height: 128,
    };

    fn flat(_: i32, _: i32) -> RoadSurface {
        Land(30)
    }

    #[test]
    fn canonical_long_route_and_negative_column_seams() {
        let a = [-323, 30, -16];
        let b = [269, 30, 83];
        let mut sampled = BTreeSet::new();
        let route = plan_road(987, a, b, WORLD, |x, z| {
            assert!(sampled.insert([x, z]));
            flat(x, z)
        })
        .unwrap();
        assert_eq!(route, plan_road(987, b, a, WORLD, flat).unwrap());
        assert!(sampled.len() <= MAX_SAMPLES);
        assert_eq!(route.centerline.first().unwrap().center.pos, a);
        assert_eq!(route.centerline.last().unwrap().center.pos, b);
        assert_eq!(route.centerline.len(), 692);
        for pair in route.centerline.windows(2) {
            assert_eq!(distance(pair[0].center.pos, pair[1].center.pos), 1);
        }
        let seam = plan_road(0, [-18, 30, -16], [1, 30, -16], WORLD, flat).unwrap();
        assert_eq!(seam.in_column([-2, -2]).count(), 2);
        assert_eq!(seam.in_column([-1, -2]).count(), 16);
        assert_eq!(seam.in_column([-1, -1]).count(), 32);
        assert_eq!(seam.in_column([0, -1]).count(), 4);
        assert_eq!(seam.tiles.len(), 60);
    }

    #[test]
    fn town_reservations_force_outward_connections() {
        let gates = |x: i32, z: i32| {
            if (x == 0 && z.abs() <= 1) || (z == 40 && (x - 90).abs() <= 1) || (x > 0 && z < 40) {
                Land(30)
            } else {
                Blocked
            }
        };
        let route = plan_road(7, [90, 30, 40], [0, 30, 0], WORLD, gates).unwrap();
        assert_eq!(route.centerline[1].center.pos, [1, 30, 0]);
        assert_eq!(
            route.centerline[route.centerline.len() - 2].center.pos,
            [90, 30, 39]
        );
        for tile in route.tiles {
            let [x, y, z] = tile.pos;
            assert_eq!(gates(x, z), Land(y));
        }
    }

    #[test]
    fn climbs_with_level_runs_and_limited_cut_and_fill() {
        let height = |x: i32, z: i32| 30 + x.div_euclid(4) + z.signum();
        let route = plan_road(42, [0, 30, 0], [240, 90, 0], WORLD, |x, z| {
            Land(height(x, z))
        })
        .unwrap();
        let mut last = None;
        let mut total = 0;
        for (i, step) in route.centerline.iter().enumerate() {
            if step.rise != 0 {
                assert_eq!(step.rise.abs(), 1);
                if let Some(j) = last {
                    assert!(i - j >= 3);
                }
                last = Some(i);
                total += step.rise;
            }
        }
        assert_eq!(total, 60);
        for tile in route.tiles {
            let [x, y, z] = tile.pos;
            assert!(y.abs_diff(height(x, z)) <= EARTHWORK);
        }
    }

    #[test]
    fn straight_level_bridge_with_dry_banks() {
        let river = |x: i32, z: i32| {
            if (-6..6).contains(&x) {
                Water(24)
            } else if z.abs() <= 1 {
                Land(25)
            } else {
                Blocked
            }
        };
        let a = [-20, 25, 0];
        let b = [20, 25, 0];
        let route = plan_road(73, a, b, WORLD, river).unwrap();
        assert_eq!(route, plan_road(73, b, a, WORLD, river).unwrap());
        assert_eq!(route.centerline.len(), 41);
        assert_eq!(route.tiles.iter().filter(|t| t.bridge).count(), 36);
        for (i, s) in route.centerline.iter().enumerate() {
            assert_eq!(s.center.pos, [i as i32 - 20, 25, 0]);
            assert_eq!(s.rise, 0);
            assert_eq!(s.center.bridge, (14..26).contains(&i));
        }
        assert_eq!(route.in_column([-1, -1]).filter(|t| t.bridge).count(), 6);
    }

    #[test]
    fn approaches_a_winding_river_from_higher_ground() {
        let valley = |x: i32, z: i32| {
            let shore = 4 + x.rem_euclid(2);
            if z.abs() < shore {
                Water(24)
            } else {
                Land(24 + (z.abs() - shore).min(48) / 4)
            }
        };
        let route = plan_road(88, [-16, 36, -290], [-16, 36, 320], WORLD, valley).unwrap();
        assert!(route.centerline.iter().any(|s| s.rise < 0));
        assert!(route.centerline.iter().any(|s| s.rise > 0));
        assert!(route.centerline.iter().any(|s| s.center.bridge));
        for tile in route.tiles {
            let [x, y, z] = tile.pos;
            match valley(x, z) {
                Water(h) => assert!(tile.bridge && y > h),
                Land(h) => assert!(y.abs_diff(h) <= EARTHWORK),
                Blocked => unreachable!(),
            }
        }
    }

    #[test]
    fn rejects_wide_water_missing_bank_and_protected_bridge_shoulder() {
        for (at, value) in [
            ([6, 0], Water(24)),
            ([6, 1], Blocked),
            ([0, -1], Blocked),
            ([0, 1], Water(32)),
        ] {
            let result = plan_road(1, [-9, 25, 0], [9, 25, 0], WORLD, |x, z| {
                if [x, z] == at {
                    value
                } else if z.abs() > 1 || x.abs() > 9 {
                    Blocked
                } else if (-6..6).contains(&x) {
                    Water(24)
                } else {
                    Land(25)
                }
            });
            assert_eq!(result, Err(RouteError::NoRoute));
        }
    }

    #[test]
    fn detours_around_cliffs_and_protected_shoulders() {
        let obstacle = |x: i32, z: i32| {
            if (-5..=5).contains(&x) && (-4..=4).contains(&z) {
                Land(50)
            } else if z == 1 && x == -14 {
                Blocked
            } else {
                Land(30)
            }
        };
        let route = plan_road(22, [-25, 30, 0], [25, 30, 0], WORLD, obstacle).unwrap();
        assert!(route.centerline.iter().any(|s| s.center.pos[2].abs() >= 6));
        for t in route.tiles {
            assert_eq!(obstacle(t.pos[0], t.pos[2]), Land(30));
        }
    }

    #[test]
    fn rejects_out_of_world_and_never_samples_outside() {
        for p in [
            [i32::MIN, 30, 0],
            [0, 30, 32768],
            [0, 125, 0],
            [1, 0, 0],
            [0, 30, 0],
        ] {
            assert_eq!(
                plan_road(1, [0, 30, 0], p, WORLD, |_, _| unreachable!()),
                Err(RouteError::InvalidEndpoint)
            );
        }
        let checked = |x, z| {
            assert!(WORLD.contains([x, z]));
            Land(30)
        };
        // At a flat boundary the road can move inward first. At the exact
        // corner neither possible starting strip fits.
        let inward = plan_road(1, [-32768, 30, 0], [-32768, 30, 8], WORLD, checked).unwrap();
        assert!(inward.tiles.iter().all(|t| WORLD.contains(xz(t.pos))));
        assert!(inward.centerline.iter().any(|s| s.center.pos[0] > -32768));
        assert_eq!(
            plan_road(
                1,
                [-32768, 30, -32768],
                [-32768, 30, -32760],
                WORLD,
                checked
            ),
            Err(RouteError::NoRoute)
        );
        let edge = plan_road(1, [32758, 30, 32766], [32767, 30, 32766], WORLD, checked).unwrap();
        assert!(edge.tiles.iter().all(|t| WORLD.contains(xz(t.pos))));
        assert_eq!(
            plan_road(1, [0, 30, 0], [1, 30, 1], WORLD, |_, _| Water(24)),
            Err(RouteError::InvalidEndpoint)
        );
    }

    #[test]
    fn fine_pass_recovers_a_narrow_off_grid_dogleg() {
        let path = |x: i32, z: i32| {
            if ((0..=24).contains(&x) && z.abs() <= 1)
                || ((22..=24).contains(&x) && (-1..=19).contains(&z))
                || ((22..=53).contains(&x) && (z - 18).abs() <= 1)
            {
                Land(30)
            } else {
                Blocked
            }
        };
        let a = [0, 30, 0];
        let b = [53, 30, 18];
        let route = plan_road(42, a, b, WORLD, path).unwrap();
        assert_eq!(route, plan_road(42, b, a, WORLD, path).unwrap());
        assert_eq!(route.centerline.len(), 72);
        assert_eq!(route.centerline[23].center.pos, [23, 30, 0]);
        for tile in route.tiles {
            let [x, y, z] = tile.pos;
            assert_eq!(path(x, z), Land(y));
        }
    }

    #[test]
    fn profile_bands_match_explicit_grade_transitions() {
        // Try every sequence of five small height windows, including
        // sequences forcing successive rises, falls and empty cooldowns.
        let windows = [
            Band(27, 30),
            Band(30, 30),
            Band(31, 31),
            Band(30, 33),
            Band(28, 32),
        ];
        for mut pattern in 0..windows.len().pow(5) {
            let mut states = BTreeSet::from([(30_i32, 0_u8)]);
            let mut grades = Grades::level(Band(30, 30));
            for _ in 0..5 {
                let window = windows[pattern % windows.len()];
                pattern /= windows.len();
                let mut next = BTreeSet::new();
                for (y, wait) in states {
                    for h in window.0..=window.1 {
                        if y == h {
                            next.insert((h, wait.saturating_sub(1)));
                        } else if wait == 0 && y.abs_diff(h) == 1 {
                            next.insert((h, 2));
                        }
                    }
                }
                grades = grades.advance(window);
                for (band, limit) in [(grades.all, 2), (grades.one, 1), (grades.two, 0)] {
                    let explicit = next
                        .iter()
                        .filter(|(_, w)| *w <= limit)
                        .map(|&(h, _)| h)
                        .collect::<BTreeSet<_>>();
                    assert_eq!((band.0..=band.1).collect::<BTreeSet<_>>(), explicit);
                }
                states = next;
            }
        }
    }

    #[test]
    fn distance_search_and_sample_budgets() {
        assert_eq!(
            plan_road(5, [0, 30, 0], [865, 30, 0], WORLD, |_, _| unreachable!()),
            Err(RouteError::TooFar)
        );
        let mut calls = 0;
        let result = plan_road(5, [0, 30, 0], [700, 30, 0], WORLD, |x, _| {
            calls += 1;
            if x == 350 {
                Blocked
            } else {
                Land(30)
            }
        });
        assert_eq!(result, Err(RouteError::NodeBudget));
        assert!(calls <= MAX_SAMPLES);
        let mut terrain = Terrain {
            bounds: WORLD,
            sample: flat,
            cache: HashMap::new(),
        };
        for x in 0..MAX_SAMPLES as i32 {
            assert_eq!(terrain.get([x, 0]), Ok(Land(30)));
        }
        assert_eq!(terrain.get([0, 0]), Ok(Land(30)));
        assert_eq!(terrain.get([0, 1]), Err(RouteError::SampleBudget));
    }
}
