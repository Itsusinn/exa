//! Reconcile one complete host snapshot. A view change can invalidate work
//! even when the resident sections and raw bytes did not change.
use super::*;
use exa_protocol::{
    distant_plan, distant_tile_block_count, valid_voxel, NearColumns, MAX_CACHED_TILES,
    MAX_DISTANT_CACHE_BYTES, MAX_LOADED_SECTIONS,
};

impl Display {
    /// Applies a complete roster, including silent removals of empty sections.
    /// All validation precedes mutation. A new session resets every watermark.
    pub fn sync(&mut self, input: Snapshot, now_ms: u64) -> Result<Changes, &'static str> {
        let view = self.validate(&input)?;
        let mut changes = if input.network.session != self.network.session {
            self.close()
        } else {
            Changes::default()
        };
        self.now = self.now.max(now_ms);
        self.world_ready = input.world_ready;
        let replan = input.network != self.network;
        if replan {
            self.move_view(input.network, input.center, &mut changes);
        }
        let mut changed = BTreeSet::new();
        self.update_versions(input.raw, &mut changed);
        // A far-only update can skip near ticket reconciliation. A new
        // epoch must still renew pending tickets for unchanged sections.
        let removed =
            if replan || !input.dirty.is_empty() || !self.targets.keys().eq(&input.sections) {
                self.update_targets(view, input.sections, &input.dirty, &mut changed)
            } else {
                Vec::new()
            };
        self.reconcile_ready(&mut changes);

        // Select against current versions before admitting any removed
        // section into fallback. This also frees expired slots first.
        self.select(&mut changes, (!replan).then_some(&changed));
        self.retire(removed, &mut changes);
        Ok(changes)
    }

    fn validate(&self, input: &Snapshot) -> Result<NearColumns, &'static str> {
        let Snapshot {
            network,
            center,
            raw,
            sections,
            ..
        } = input;
        let invalid_view = "invalid or stale network view";
        let view = NearColumns::around(*center).ok_or(invalid_view)?;
        if network.session == 0
            || network.epoch == 0
            || *network < self.network
            || (*network == self.network && (self.roots.is_empty() || *center != self.center))
        {
            return Err(invalid_view);
        }
        if sections.len() > MAX_LOADED_SECTIONS
            || sections
                .iter()
                .any(|&s| !valid_voxel(s) || s.iter().any(|v| v % CHUNK_EDGE != 0))
        {
            return Err("invalid near grid");
        }
        if raw.len() > MAX_CACHED_TILES
            || raw
                .keys()
                .copied()
                .map(distant_tile_block_count)
                .sum::<Option<usize>>()
                .is_none_or(|bytes| bytes > MAX_DISTANT_CACHE_BYTES)
        {
            return Err("invalid raw cache");
        }

        Ok(view)
    }

    fn move_view(&mut self, network: Network, center: [i32; 2], changes: &mut Changes) {
        let plan = distant_plan(center);
        self.roots = plan.roots.into_iter().collect();
        self.leaves = plan.leaves;
        self.wanted = plan.nodes.into_iter().collect();
        self.network = network;
        self.center = center;
        self.far.retain(|&tile, old| {
            if self.roots.contains(&ancestor(tile, 32)) {
                return true;
            }
            changes.released.insert(old.ticket);
            self.vertices -= old.vertices;
            false
        });
    }

    fn update_versions(&mut self, raw: BTreeMap<Tile, Version>, changed: &mut BTreeSet<Tile>) {
        if raw != self.raw {
            self.raw = raw;
            for (&tile, &version) in &self.raw {
                let stamp = self.known.entry(tile).or_insert(version);
                if version.mesh_revision > stamp.mesh_revision {
                    *stamp = version;
                    if self.far.contains_key(&tile) {
                        changed.insert(ancestor(tile, 32));
                    }
                }
            }
        }
        // Every raw tile has a watermark. Extra entries are retained only
        // while an older copy can still be selected for display.
        if self.known.len() > self.raw.len() {
            self.known
                .retain(|k, _| self.raw.contains_key(k) || self.far.contains_key(k));
        }
    }

    fn update_targets(
        &mut self,
        view: NearColumns,
        sections: BTreeSet<Section>,
        dirty: &BTreeSet<Section>,
        changed: &mut BTreeSet<Tile>,
    ) -> Vec<(Section, Resident)> {
        let mut removed = Vec::new();
        let inside = |[x, _, z]: Section| view.contains([x / CHUNK_EDGE, z / CHUNK_EDGE]);
        // All resident sections have a target. Detach them in key order
        // while removing targets so fallback admission stays deterministic.
        self.targets.retain(|&s, _| {
            if sections.contains(&s) && inside(s) {
                return true;
            }
            if let Some(resident) = self.near.remove(&s) {
                changed.insert(ancestor(fine(s), 32));
                removed.push((s, resident));
            }
            false
        });
        for origin in sections.into_iter().filter(|&s| inside(s)) {
            let old = self.targets.get(&origin);
            let installed = self.near.get(&origin).map(|r| &r.ticket);
            if dirty.contains(&origin)
                || old.is_none()
                || (old != installed
                    && !matches!(old, Some(Ticket::Near { network: n, .. }) if *n == self.network))
            {
                if installed.is_some() {
                    changed.insert(ancestor(fine(origin), 32));
                }
                self.serial += 1;
                self.targets.insert(
                    origin,
                    Ticket::Near {
                        network: self.network,
                        origin,
                        serial: self.serial,
                    },
                );
            }
        }
        removed
    }

    // The mesher has consumed the dirty flag. Retag staged geometry only
    // if both revisions still match in the new view of this session.
    fn reconcile_ready(&mut self, changes: &mut Changes) {
        let stale: Vec<_> = self
            .ready
            .keys()
            .copied()
            .filter(|&t| !self.current(t))
            .collect();
        for ticket in stale {
            let count = self.ready.remove(&ticket).unwrap();
            if let Ticket::Far { tile, version, .. } = ticket {
                let new = Ticket::Far {
                    network: self.network,
                    tile,
                    version,
                };
                if self.current(new) {
                    self.ready.insert(new, count);
                    changes.retagged.insert(ticket, new);
                    continue;
                }
            }
            changes.cancelled.insert(ticket);
        }
    }

    fn retire(&mut self, removed: Vec<(Section, Resident)>, changes: &mut Changes) {
        let mut vertices = self.fallback_vertices();
        for (origin, mut old) in removed {
            changes.unloaded.insert(old.ticket);
            if old.vertices > 0
                && in_radius(fine(origin), self.center, FAR_FINE_RADIUS)
                && !self.cut.far.contains(&fine(origin))
                && self.fallback.len() < MAX_FALLBACK
                && old.vertices <= MAX_FALLBACK_VERTICES - vertices
            {
                old.since_ms = self.now;
                vertices += old.vertices;
                self.fallback.push(old);
            } else {
                changes.released.insert(old.ticket);
            }
        }
    }
}
