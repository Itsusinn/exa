use super::*;

#[derive(Clone, Copy)]
pub(super) enum Query {
    Region(Xz),
    #[cfg(test)]
    Pair(Pair),
}

impl Query {
    fn region(self) -> Option<Xz> {
        match self {
            Self::Region(key) => Some(key),
            #[cfg(test)]
            Self::Pair(_) => None,
        }
    }

    fn bounds(self) -> Rect {
        match self {
            Self::Region(key) => Rect::region(key),
            #[cfg(test)]
            Self::Pair([a, b]) => Rect::between(a, b),
        }
    }
}

enum State {
    Processing(Work),
    Complete(Arc<RoadPatch>),
}

struct Work {
    pending: VecDeque<Edge>,
    stage: Stage,
    patch: RoadPatch,
}

enum Stage {
    Discover,
    Next,
    FindCompetitors {
        pair: Pair,
        route: Route,
    },
    Compare {
        pair: Pair,
        route: Route,
        earlier: VecDeque<Edge>,
    },
}

/// Drop to cancel. A poll reads up to 24 new buckets, performs at most one
/// bounded search, and limits warm-cache processing to 32 steps.
pub(crate) struct RoadJob<'a> {
    planner: Planner<'a>,
    query: Query,
    state: State,
}

impl<'a> RoadJob<'a> {
    pub(super) fn new(net: &'a RoadNetwork, query: Query) -> Self {
        Self {
            planner: Planner {
                net,
                local: BTreeMap::new(),
            },
            query,
            state: State::Processing(Work {
                pending: VecDeque::new(),
                stage: Stage::Discover,
                patch: RoadPatch {
                    region: query.region(),
                    ..RoadPatch::default()
                },
            }),
        }
    }

    pub fn poll(&mut self) -> Result<Arc<RoadPatch>, NetworkError> {
        let work = match &mut self.state {
            State::Complete(patch) => return Ok(patch.clone()),
            State::Processing(work) => work,
        };
        let net = self.planner.net;
        let patch = if let Some(hit) = self.query.region().and_then(|key| net.patches.get(key)) {
            hit
        } else {
            // Only an exhausted queue with no outstanding comparison can publish.
            let patch = Arc::new(work.advance(&mut self.planner, self.query)?);
            if let Some(key) = patch.region {
                net.patches.put(key, patch.clone());
            }
            patch
        };
        self.state = State::Complete(patch.clone());
        Ok(patch)
    }
}

impl Work {
    fn advance(
        &mut self,
        planner: &mut Planner<'_>,
        query: Query,
    ) -> Result<RoadPatch, NetworkError> {
        let bounds = query.bounds();
        let mut reads = 24;
        let mut search = true;
        let mut steps = 32;
        while steps > 0 {
            match &mut self.stage {
                Stage::Discover => {
                    self.pending = planner.candidates(bounds, &mut reads)?;
                    #[cfg(test)]
                    if let Query::Pair(pair) = query {
                        self.pending.retain(|edge| edge.pair == pair);
                    }
                    self.stage = Stage::Next;
                }
                Stage::Next => {
                    steps -= 1;
                    let Some(edge) = self.pending.front_mut() else {
                        return Ok(std::mem::take(&mut self.patch));
                    };
                    let route = planner.raw(edge, &mut search)?;
                    let pair = edge.pair;
                    self.pending.pop_front();
                    if let Some(route) = route.filter(|r| {
                        self.patch.region.is_none()
                            || r.footprint()
                                .iter()
                                .any(|t| bounds.contains(horizontal(t.pos)))
                    }) {
                        self.stage = Stage::FindCompetitors { pair, route };
                    }
                }
                Stage::FindCompetitors { pair, route } => {
                    // Discovery shares a step with the first comparison or acceptance.
                    let bounds = route_bounds(pair[0], route);
                    let mut earlier = planner.candidates(bounds, &mut reads)?;
                    earlier.retain(|edge| rank(edge.pair) < rank(*pair));
                    self.stage = Stage::Compare {
                        pair: *pair,
                        route: route.clone(),
                        earlier,
                    };
                }
                Stage::Compare {
                    pair,
                    route,
                    earlier,
                } => {
                    steps -= 1;
                    // A higher-priority raw route vetoes the whole candidate even
                    // if it loses elsewhere. Dependencies stop after one hop.
                    if let Some(edge) = earlier.front_mut() {
                        let other = planner.raw(edge, &mut search)?;
                        earlier.pop_front();
                        if other.is_some_and(|other| conflict(route, &other)) {
                            self.stage = Stage::Next;
                        }
                    } else {
                        self.patch.accept(*pair, route);
                        self.stage = Stage::Next;
                    }
                }
            }
        }
        Err(NetworkError::Yield)
    }
}

fn route_bounds(start: Xz, route: &RoadRoute) -> Rect {
    let mut bounds = Rect::between(start, start);
    for tile in route.footprint() {
        for (i, v) in horizontal(tile.pos).into_iter().enumerate() {
            bounds.lo[i] = bounds.lo[i].min(v);
            bounds.hi[i] = bounds.hi[i].max(v);
        }
    }
    bounds
}
