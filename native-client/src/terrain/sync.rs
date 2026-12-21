use super::*;
use exa_protocol::CHUNK_EDGE;

impl Terrain {
    fn clear(&mut self) -> Changes {
        let changes = self.display.close();
        self.near.reset(0);
        self.network = Network::default();
        self.staged.clear();
        self.refresh.clear();
        self.bounds.clear();
        self.equipment = 0;
        self.far_error = None;
        changes
    }

    pub(super) fn sync(
        &mut self,
        session: &mut Session,
        now: u64,
    ) -> Result<Changes, &'static str> {
        let demo = session.demo();
        let m = &mut session.model;
        let generation = session.generation;
        if std::mem::take(&mut self.rebuild) {
            // The caller has cleared device handles on loss. Old tickets no longer own releasable resources.
            let _ = self.clear();
            self.display = Display::default();
            session.distant_mesher.reset();
            m.distant.dirty.extend(
                m.distant
                    .tiles
                    .keys()
                    .filter(|k| m.distant.desired.contains(k))
                    .copied(),
            );
        }
        if !m.ready || (!demo && m.distant.epoch == 0) {
            return Ok(if self.network.session != 0 {
                self.clear()
            } else {
                Changes::default()
            });
        }

        // Roaming uses a fixed 4x4 grid and centre. The local epoch only allocates near tickets in Display.
        let network = Network {
            session: generation,
            epoch: m.distant.epoch.max(1),
        };
        let first = generation != self.network.session;
        if first {
            m.dirty_chunks.extend(m.terrain.blocks.keys().copied());
        }
        let equipment_changed = self.equipment != m.equipment_geometry_revision;
        if equipment_changed {
            // Unconfirmed complete meshes also carry old anchors and cannot publish under earlier tickets.
            for &t in self.staged.keys() {
                if let Ticket::Near { origin, .. } = t {
                    if self.display.ready().contains_key(&t) {
                        m.dirty_chunks.insert(origin);
                    }
                }
            }
        }
        let dirty = self.near.take_dirty(m, generation);
        let d = &m.distant;
        let view_changed = self.network != network;
        let changed = view_changed
            || self.revision != m.revision
            || !dirty.is_empty()
            || self.display.raw().len() != d.tiles.len()
            || d.dirty.iter().any(|k| {
                d.tiles.get(k).is_some_and(|t| {
                    self.display.raw().get(k).map(|v| v.mesh_revision) != Some(t.mesh_revision)
                })
            });
        let mut changes = Changes::default();
        if changed {
            // Views and chunks can arrive separately. Reschedule resident sections on reentry even without new packets.
            let reenter = view_changed
                && !first
                && m.terrain
                    .blocks
                    .keys()
                    .any(|p| !self.display.near_targets().contains_key(p) && !dirty.contains(p));
            let snapshot = Snapshot {
                network,
                center: if demo { [1, 1] } else { d.center },
                world_ready: m.ready,
                raw: d
                    .tiles
                    .iter()
                    .map(|(&k, t)| {
                        (
                            k,
                            Version {
                                revision: t.revision,
                                mesh_revision: t.mesh_revision,
                            },
                        )
                    })
                    .collect(),
                sections: m.terrain.blocks.keys().copied().collect(),
                dirty,
            };
            changes = self.display.sync(snapshot, now)?;
            self.network = network;
            self.revision = m.revision;
            if first {
                self.refresh.clear();
                self.bounds.clear();
                self.equipment = 0;
                self.far_error = None;
            }
            for ticket in &changes.cancelled {
                self.staged.remove(ticket);
            }
            for (old, &new) in &changes.retagged {
                if let Some(data) = self.staged.remove(old) {
                    self.staged.insert(new, data);
                }
            }
            let revoked = changes.cancelled.iter().any(|t| {
                matches!(t, Ticket::Near { origin, .. } if self.display.near_targets().contains_key(origin))
            });
            if reenter || revoked {
                // Near already marked extracted empty sections reusable. Reacquire unpublished results on cancellation.
                // Reschedule only sections awaiting handoff and retain resources still on screen.
                self.near.reset(0);
                m.dirty_chunks
                    .extend(self.display.pending_near().map(|(p, _)| p));
                self.near.take_dirty(m, generation);
            }
        }
        if first || equipment_changed {
            self.update_bounds(m);
        }
        if changed || equipment_changed {
            let current = |p: &Section| {
                self.display.near().get(p).is_some_and(|r| {
                    r.vertices != 0 && self.display.near_targets().get(p) == Some(&r.ticket)
                })
            };
            self.refresh.retain(current);
            self.staged.retain(|t, data| {
                !matches!(data, Geometry::Anchors(_))
                    || matches!(t, Ticket::Near { origin, .. } if !equipment_changed
                        && self.refresh.contains(origin) && self.display.near_targets().get(origin) == Some(t))
            });
        }
        Ok(changes)
    }

    fn update_bounds(&mut self, m: &Model) {
        self.equipment = m.equipment_geometry_revision;
        let next = m
            .terrain
            .equipment
            .values()
            .map(|d| (d.origin, d.size()))
            .collect();
        // Occupied equipment cells hide neighbouring block anchors. Include a one-cell halo and floor negative coordinates.
        for &(origin, size) in self.bounds.symmetric_difference(&next) {
            let range = |i: usize| {
                let low = (origin[i] - 1).div_euclid(CHUNK_EDGE);
                let high = (origin[i] + size[i]).div_euclid(CHUNK_EDGE);
                (low..=high).map(|c| c * CHUNK_EDGE)
            };
            for x in range(0) {
                for y in range(1) {
                    for z in range(2) {
                        self.refresh.insert([x, y, z]);
                    }
                }
            }
        }
        self.bounds = next;
    }
}
