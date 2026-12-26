use super::*;

#[derive(Debug, PartialEq, Eq)]
pub enum StageError {
    Stale,
    Duplicate,
    OverBudget,
}

#[derive(Debug, PartialEq, Eq, Default)]
pub struct Uploads {
    /// Always safe to prepare against this snapshot. Recheck at completion.
    pub tickets: Vec<Ticket>,
    /// A received coarse leaf that can unlock space for a deferred result.
    pub prioritize: Option<Tile>,
}

impl Display {
    pub(super) fn current(&self, ticket: Ticket) -> bool {
        match ticket {
            Ticket::Near { origin, .. } => self.targets.get(&origin) == Some(&ticket),
            Ticket::Far {
                network,
                tile,
                version,
            } => {
                network == self.network
                    && self.wanted.contains(&tile)
                    && self.raw.get(&tile) == Some(&version)
                    && self.known.get(&tile) == Some(&version)
            }
        }
    }

    /// CPU completion only. Vertices are counted before indexing. The caller
    /// retains the geometry, including any deferred result, under this ticket.
    pub fn stage(&mut self, ticket: Ticket, vertices: usize) -> Result<(), StageError> {
        if !self.current(ticket) {
            return Err(StageError::Stale);
        }
        let duplicate = match ticket {
            Ticket::Near { origin, .. } => {
                self.near.get(&origin).is_some_and(|r| r.ticket == ticket)
            }
            Ticket::Far { tile, version, .. } => {
                let cap = if tile.stride == 1 {
                    MAX_FINE_VERTICES
                } else {
                    MAX_COARSE_VERTICES
                };
                if vertices > cap {
                    return Err(StageError::OverBudget);
                }
                self.far.get(&tile).is_some_and(|old| {
                    matches!(old.ticket,
                    Ticket::Far {version:v,..} if version == v)
                })
            }
        };
        if duplicate || self.ready.contains_key(&ticket) {
            return Err(StageError::Duplicate);
        }
        self.ready.insert(ticket, vertices);
        Ok(())
    }

    fn coarsenable(&self, tile: Tile) -> bool {
        tile.stride > 1
            && self.leaves.contains(&tile)
            && !in_radius(tile, self.center, FAR_FINE_RADIUS)
            && !self.far.contains_key(&tile)
    }

    /// Eviction candidates only. The host keeps ownership until released.
    pub fn reclaimable(&self) -> impl Iterator<Item = (&Tile, &Resident)> {
        self.far
            .iter()
            .filter(|(k, _)| !self.wanted.contains(k) && !self.cut.far.contains(k))
    }

    fn coarsening_candidates(&self, tile: Tile) -> impl Iterator<Item = Tile> + '_ {
        self.coarsenable(tile)
            .then(|| self.far.keys())
            .into_iter()
            .flatten()
            .copied()
            .filter(move |k| {
                k.stride < tile.stride
                    && ancestor(*k, tile.stride) == tile
                    && !self.wanted.contains(k)
            })
    }

    /// None means wait. Never evict an active node just to start an upload.
    fn victims(&self, tile: Tile) -> Option<Vec<Tile>> {
        if self.far.len() < MAX_NODES || self.far.contains_key(&tile) {
            return Some(Vec::new());
        }
        let inactive = self.reclaimable().min_by_key(|(k, r)| (r.since_ms, **k));
        if let Some((&key, _)) = inactive {
            return Some(vec![key]);
        }
        let children: Vec<_> = self.coarsening_candidates(tile).collect();
        (!children.is_empty()).then_some(children)
    }

    fn preferred(&self) -> Option<Tile> {
        for &child in self.far.keys().filter(|k| !self.wanted.contains(k)) {
            let mut key = child;
            while key.stride < Tile::ROOT_STRIDE {
                key = ancestor(key, key.stride * 2);
                if self.coarsenable(key)
                    && self.raw.contains_key(&key)
                    && self.raw.get(&key) == self.known.get(&key)
                {
                    return Some(key);
                }
            }
        }
        None
    }

    /// At capacity allow one new remote key per decision, so a batch never
    /// promises the same eviction slot twice. Existing keys need no new slot.
    pub fn uploads(&self, limit: usize) -> Uploads {
        let mut result = Uploads::default();
        let mut spare = MAX_NODES - self.far.len();
        let has_inactive = std::cell::LazyCell::new(|| self.reclaimable().next().is_some());
        let mut blocked = false;
        for &ticket in self.ready.keys() {
            if result.tickets.len() >= limit {
                break;
            }
            if let Ticket::Far { tile, .. } = ticket {
                if !self.far.contains_key(&tile) {
                    if spare == 0 {
                        if self.far.len() == MAX_NODES
                            && (*has_inactive || self.coarsening_candidates(tile).next().is_some())
                        {
                            result.tickets.push(ticket);
                            return result;
                        }
                        blocked = true;
                        continue;
                    }
                    spare -= 1;
                }
            }
            result.tickets.push(ticket);
        }
        if blocked && result.tickets.is_empty() {
            result.prioritize = self.preferred();
        }
        result
    }

    /// Publish only completed host resources. A batch has a single visible cut.
    /// Ignored completions never remove an existing resource. Empty batches also
    /// advance the monotonic fallback clock, including while playback is waiting.
    pub fn complete(&mut self, tickets: impl IntoIterator<Item = Ticket>, now_ms: u64) -> Changes {
        self.now = self.now.max(now_ms);
        let mut changes = Changes::default();
        for ticket in tickets {
            let Some(&vertices) = self.ready.get(&ticket) else {
                continue;
            };
            let new = Resident {
                ticket,
                vertices,
                since_ms: self.now,
            };
            let old = match ticket {
                Ticket::Near { origin, .. } => self.near.insert(origin, new),
                Ticket::Far { tile, .. } => {
                    let Some(victims) = self.victims(tile) else {
                        continue;
                    };
                    let freed: usize = victims.iter().map(|k| self.far[k].vertices).sum();
                    let replaced = self.far.get(&tile).map_or(0, |r| r.vertices);
                    let total = self.vertices - freed - replaced + vertices;
                    if total > MAX_VERTICES {
                        continue;
                    }
                    for key in victims {
                        let victim = self.far.remove(&key).unwrap();
                        // Only evicting a far key can retire its last reference.
                        if !self.raw.contains_key(&key) {
                            self.known.remove(&key);
                        }
                        changes.released.insert(victim.ticket);
                    }
                    self.vertices = total;
                    self.far.insert(tile, new)
                }
            };
            if let Some(r) = old {
                changes.released.insert(r.ticket);
            }
            self.ready.remove(&ticket);
            changes.installed.push(ticket);
        }
        if changes.installed.is_empty() {
            self.expire(&mut changes);
        } else {
            let roots = changes
                .installed
                .iter()
                .chain(&changes.released)
                .map(|t| match *t {
                    Ticket::Far { tile, .. } => tile.root(),
                    Ticket::Near { origin, .. } => fine(origin).root(),
                })
                .collect();
            self.select(&mut changes, Some(&roots));
        }
        changes
    }
}
