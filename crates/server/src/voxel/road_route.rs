//! Bounded, directed, weighted A* for a single pair of town exits.
//! Plan against the same immutable terrain and reservations for near and far
//! generation. Clip only the finished footprint, never the search or its input.

use std::collections::{BTreeMap, HashMap};

mod search;
pub(crate) use search::plan_road;

type Xz = [i32; 2];
type Point = [i32; 3];
pub(crate) const MAX_DISTANCE: u32 = 864;
pub(crate) const MAX_DETOUR: u32 = 160;
const MAX_SAMPLES: usize = 16_384;
const MAX_SPAN: u32 = 12;
pub(crate) const EARTHWORK: u32 = 2;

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
    fn length_limit(self, a: Point, b: Point) -> Result<u32, RouteError> {
        if self.limit <= 0
            || self.height < 5
            || xz(a) == xz(b)
            || [a, b]
                .iter()
                .any(|&p| !self.contains(xz(p)) || !self.road_y(p[1]))
        {
            return Err(RouteError::InvalidEndpoint);
        }
        let direct = distance(a, b);
        if direct > MAX_DISTANCE {
            return Err(RouteError::TooFar);
        }
        Ok(direct + MAX_DETOUR)
    }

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
    fn validate_exit(&mut self, p: Point) -> Result<(), RouteError> {
        if !matches!(self.get(xz(p))?, RoadSurface::Land(h) if h.abs_diff(p[1]) <= EARTHWORK) {
            return Err(RouteError::InvalidEndpoint);
        }
        if land_cost(self.strip(p, [1, 0])?, p[1]).is_none()
            && land_cost(self.strip(p, [0, 1])?, p[1]).is_none()
        {
            return Err(RouteError::NoRoute);
        }
        Ok(())
    }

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
mod tests;
