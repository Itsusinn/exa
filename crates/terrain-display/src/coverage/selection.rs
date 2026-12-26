use super::*;
use crate::Coverage;
use exa_protocol::SECTIONS_PER_COLUMN;

#[cfg(test)]
mod incremental;

/// Empty meshes belong to the cut as well. Fallback sections are visible
/// separately via Display::fallback, and contribute no completed area.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Cut {
    pub near: BTreeSet<Section>,
    pub far: BTreeSet<Tile>,
    pub near_columns: BTreeSet<Tile>,
    pub complete_roots: BTreeSet<Tile>,
    pub covered_columns: usize,
}

/// Counts outside Display, including host jobs, the CPU mesher and its ready slot.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Work {
    pub near_pending: usize,
    pub far_pending: usize,
    pub in_flight: usize,
    pub ready: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    pub level: Option<Coverage>,
    pub near_total: usize,
    pub near_current: usize,
    pub guard_total: usize,
    pub guard_current: usize,
    pub roots_total: usize,
    pub roots_covered: usize,
    pub columns_total: usize,
    pub covered_columns: usize,
    pub wanted: usize,
    pub received: usize,
    pub uploaded: usize,
    pub outdated: usize,
    pub staged: usize,
    pub nodes: usize,
    pub vertices: usize,
    pub fallback_sections: usize,
    pub fallback_vertices: usize,
    pub expired: usize,
}

fn square([x, z]: [i32; 2], radius: i32) -> impl Iterator<Item = Tile> {
    (x - radius..=x + radius)
        .flat_map(move |i| (z - radius..=z + radius).map(move |j| [i, j]))
        .filter(|&c| valid_column(c))
        .map(|c| Tile {
            origin: c.map(|v| v * CHUNK_EDGE),
            stride: 1,
        })
}

struct Tree<'a> {
    display: &'a Display,
    present: BTreeSet<Tile>,
    available: BTreeSet<Tile>,
    near: &'a BTreeSet<Tile>,
    selected: Vec<Tile>,
}

impl Tree<'_> {
    fn mark(&mut self, mut tile: Tile) {
        while self.present.insert(tile) && tile.stride < Tile::ROOT_STRIDE {
            tile = ancestor(tile, tile.stride * 2);
        }
    }

    /// Return the number of covered columns. Descendants remain provisional
    /// until all four quadrants are covered or the parent is unavailable.
    fn visit(&mut self, tile: Tile) -> usize {
        if !self.present.contains(&tile) {
            return 0;
        }
        if self.near.contains(&tile) {
            return 1;
        }
        let area = usize::from(tile.stride).pow(2);
        let use_parent = self.available.contains(&tile)
            && (tile.stride == 1 || !in_radius(tile, self.display.center, FAR_FINE_RADIUS));
        let split = self.display.wanted.contains(&tile) && !self.display.leaves.contains(&tile);
        if !use_parent || split {
            let start = self.selected.len();
            let covered = tile
                .children()
                .into_iter()
                .flatten()
                .map(|child| self.visit(child))
                .sum::<usize>();
            if !use_parent || covered == area {
                return covered;
            }
            self.selected.truncate(start);
        }
        self.selected.push(tile);
        area
    }
}

impl Display {
    fn obsolete(&self, tile: Tile, r: &Resident) -> bool {
        let Ticket::Far { version, .. } = r.ticket else {
            unreachable!()
        };
        self.known.get(&tile).is_some_and(|&v| v != version)
    }

    fn build_cut(&self, roots: Option<&BTreeSet<Tile>>) -> Cut {
        let included = |tile: Tile| roots.is_none_or(|set| set.contains(&tile.root()));
        let mut counts = BTreeMap::<Tile, usize>::new();
        let mut visible_near = BTreeSet::new();
        for (&s, r) in &self.near {
            if !included(fine(s)) {
                continue;
            }
            let current = self.targets[&s] == r.ticket;
            if current || self.cut.near.contains(&s) {
                visible_near.insert(s);
            }
            // An edit may keep an existing complete column on screen. A
            // hidden or partial column must finish the edit before takeover.
            if current || self.cut.near_columns.contains(&fine(s)) {
                *counts.entry(fine(s)).or_default() += 1;
            }
        }
        let near_columns: BTreeSet<_> = counts
            .into_iter()
            .filter_map(|(tile, n)| (n == SECTIONS_PER_COLUMN).then_some(tile))
            .collect();
        let mut tree = Tree {
            display: self,
            near: &near_columns,
            present: BTreeSet::new(),
            available: BTreeSet::new(),
            selected: Vec::new(),
        };
        for (&tile, r) in &self.far {
            if included(tile) && (self.cut.far.contains(&tile) || !self.obsolete(tile, r)) {
                tree.mark(tile);
                tree.available.insert(tile);
            }
        }
        for &tile in &near_columns {
            tree.mark(tile);
        }
        let mut cut = Cut::default();
        for &root in roots.unwrap_or(&self.roots) {
            let covered = tree.visit(root);
            cut.covered_columns += covered;
            if covered == usize::from(root.stride).pow(2) {
                cut.complete_roots.insert(root);
            }
        }
        cut.far = tree.selected.into_iter().collect();
        cut.near_columns = near_columns;
        visible_near.retain(|&s| !cut.far.contains(&fine(s)));
        cut.near = visible_near;
        cut
    }

    // A view change can change the split rule or remove a whole root. Within a
    // view, all dependencies of a tile (including its near column) share a root.
    pub(super) fn select(&mut self, changes: &mut Changes, dirty: Option<&BTreeSet<Tile>>) {
        if dirty.is_some_and(BTreeSet::is_empty) {
            self.expire(changes);
            return;
        }
        let dirty = dirty.filter(|roots| roots.len() < self.roots.len());
        let next = self.build_cut(dirty);
        let replace = |key: Tile| dirty.is_none_or(|set| set.contains(&key.root()));
        for tile in next.far.difference(&self.cut.far) {
            self.far.get_mut(tile).unwrap().since_ms = self.now;
        }
        let old = &mut self.cut;
        old.far.retain(|tile| {
            if !replace(*tile) {
                return true;
            }
            if !next.far.contains(tile) {
                if let Some(r) = self.far.get_mut(tile) {
                    r.since_ms = self.now;
                }
            }
            false
        });
        if let Some(roots) = dirty {
            old.near.retain(|&s| !replace(fine(s)));
            old.near_columns.retain(|&k| !replace(k));
            old.complete_roots.retain(|k| !roots.contains(k));
            old.far.extend(next.far);
            old.near.extend(next.near);
            old.near_columns.extend(next.near_columns);
            old.complete_roots.extend(next.complete_roots);
            old.covered_columns = old.near_columns.len()
                + old
                    .far
                    .iter()
                    .map(|t| usize::from(t.stride).pow(2))
                    .sum::<usize>();
        } else {
            self.cut = next;
        }
        self.expire(changes);
    }

    pub(super) fn expire(&mut self, changes: &mut Changes) {
        self.fallback.retain(|r| {
            let Ticket::Near { origin, .. } = r.ticket else {
                unreachable!()
            };
            let tile = fine(origin);
            let replaced = self.near.contains_key(&origin)
                || self.cut.near_columns.contains(&tile)
                || Tile::STRIDES
                    .iter()
                    .any(|&s| self.cut.far.contains(&ancestor(tile, s)));
            if !replaced && self.roots.contains(&tile.root()) {
                if self.now - r.since_ms <= FALLBACK_MS {
                    return true;
                }
                self.expired += 1;
            }
            changes.released.insert(r.ticket);
            false
        });
    }

    /// Count installed near sections with current tickets, including empty meshes.
    pub fn near_current(&self) -> usize {
        // Every resident has a target, so equal lengths align both maps in key order.
        if self.near.len() == self.targets.len() {
            return self
                .near
                .iter()
                .zip(&self.targets)
                .filter(|&((origin, resident), (key, ticket))| {
                    origin == key && resident.ticket == *ticket
                })
                .count();
        }
        self.near
            .iter()
            .filter(|&(origin, resident)| self.targets.get(origin) == Some(&resident.ticket))
            .count()
    }

    /// Unlike area, checkpoints require current versions. A stale active
    /// resource can preserve continuity but never certify a completed edit.
    pub fn report(&self, work: Work) -> Report {
        let near_total = exa_protocol::NearColumns::around(self.center)
            .map_or(0, |view| view.column_count() * SECTIONS_PER_COLUMN);
        let near_current = self.near_current();
        let mut guard_total = 0;
        let mut guard_current = 0;
        for tile in square(self.center, FAR_FINE_RADIUS) {
            guard_total += 1;
            let near_current_column = self.cut.near_columns.contains(&tile)
                && (0..SECTIONS_PER_COLUMN).all(|y| {
                    let origin = [tile.origin[0], y as i32 * CHUNK_EDGE, tile.origin[1]];
                    self.near[&origin].ticket == self.targets[&origin]
                });
            if near_current_column
                || (self.cut.far.contains(&tile) && !self.obsolete(tile, &self.far[&tile]))
            {
                guard_current += 1;
            }
        }
        let mut received = 0;
        let mut uploaded = 0;
        let mut outdated = 0;
        for tile in &self.wanted {
            let raw = self.raw.get(tile);
            let resident = self.far.get(tile);
            received += usize::from(raw.is_some());
            uploaded += usize::from(resident.is_some());
            if let Some(version) = raw {
                if !resident.is_some_and(|r| {
                    matches!(r.ticket, Ticket::Far {version:v,..}
                        if v == *version && !self.obsolete(*tile,r))
                }) {
                    outdated += 1;
                }
            }
        }
        let near = self.world_ready
            && !self.roots.is_empty()
            && near_current == near_total
            && work.near_pending == 0;
        let guard = near && guard_current == guard_total;
        let full = guard
            && !self.wanted.is_empty()
            && received == self.wanted.len()
            && uploaded == received
            && outdated == 0
            && self.ready.is_empty()
            && self.fallback.is_empty()
            && work == Work::default()
            && self.cut.complete_roots == self.roots;
        let level = if full {
            Some(Coverage::Full)
        } else if guard {
            Some(Coverage::Guard)
        } else if near {
            Some(Coverage::Near)
        } else {
            None
        };
        Report {
            level,
            near_total,
            near_current,
            guard_total,
            guard_current,
            roots_total: self.roots.len(),
            roots_covered: self.cut.complete_roots.len(),
            columns_total: self.roots.len() * usize::from(Tile::ROOT_STRIDE).pow(2),
            covered_columns: self.cut.covered_columns,
            wanted: self.wanted.len(),
            received,
            uploaded,
            outdated,
            staged: self.ready.len(),
            nodes: self.far.len(),
            vertices: self.vertices,
            fallback_sections: self.fallback.len(),
            fallback_vertices: self.fallback_vertices(),
            expired: self.expired,
        }
    }
}
