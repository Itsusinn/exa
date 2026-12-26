//! Per-frame upload decisions. Only unconfirmed geometry survives into the next frame.
use super::*;
use exa_client_session::distant::ReadyMesh;
use exa_terrain_display::coverage::StageError;
use std::time::Duration;

pub(super) const BUDGET: Duration = Duration::from_millis(2);
const MAX_ATTEMPTS: usize = 2;

#[derive(Default)]
#[must_use = "complete the batch even when no upload was accepted"]
pub(super) struct UploadBatch {
    attempts: usize,
    submitted: Vec<Ticket>,
}

impl UploadBatch {
    fn allows(&self, limit: usize, elapsed: Duration) -> bool {
        self.attempts < limit && (self.attempts == 0 || elapsed < BUDGET)
    }

    fn attempt(
        &mut self,
        terrain: &mut Terrain,
        ticket: Ticket,
        upload: &mut impl FnMut(Ticket, &Geometry) -> bool,
    ) -> bool {
        self.attempts += 1;
        let data = &terrain.staged[&ticket];
        if !upload(ticket, data) {
            return false;
        }
        // Anchors update a resident resource in place. Full meshes await the shared display cut.
        if let (Ticket::Near { origin, .. }, Geometry::Anchors(_)) = (ticket, data) {
            terrain.staged.remove(&ticket);
            terrain.refresh.remove(&origin);
        } else {
            self.submitted.push(ticket);
        }
        true
    }

    pub(super) fn complete(self, terrain: &mut Terrain, changes: &mut Changes, now: u64) -> usize {
        // Even an empty batch advances fallback expiry. Keep any uninstalled meshes for retry.
        let done = terrain.display.complete(self.submitted, now);
        for ticket in &done.installed {
            terrain.staged.remove(ticket);
        }
        changes.installed = done.installed;
        changes.released.extend(done.released);
        self.attempts
    }
}

pub(super) fn on_border(tile: exa_protocol::DistantTileKey, center: [i32; 2]) -> bool {
    use exa_protocol::{CHUNK_EDGE, FAR_FINE_RADIUS, VIEW_RADIUS};
    if tile.stride != 1 {
        return false;
    }
    let [x, z] = tile.origin.map(|v| v.div_euclid(CHUNK_EDGE));
    let radius = x.abs_diff(center[0]).max(z.abs_diff(center[1]));
    radius > VIEW_RADIUS as u32 && radius <= FAR_FINE_RADIUS as u32
}

impl Terrain {
    pub(super) fn upload_frame(
        &mut self,
        session: &mut Session,
        elapsed: impl Fn() -> Duration,
        mut upload: impl FnMut(Ticket, &Geometry) -> bool,
    ) -> UploadBatch {
        let mut batch = UploadBatch::default();
        if self.network.session == 0 {
            return batch;
        }
        session
            .distant_mesher
            .set_fallback_columns(self.display.fallback_priority().into_iter());
        let near_limit = MAX_ATTEMPTS - usize::from(self.reserve_far(session));
        let mut retry = false;
        while batch.allows(near_limit, elapsed()) {
            let Some(ticket) = self.next_near(session, &batch.submitted) else {
                break;
            };
            if !batch.attempt(self, ticket, &mut upload) {
                retry = true;
                break;
            }
        }
        // Leave the rejected result staged without scheduling more work or duplicating a refresh.
        if !retry {
            self.near.schedule(
                &session.model,
                session.model.body.position,
                self.refresh.iter().copied(),
            );
        }
        if batch.allows(MAX_ATTEMPTS, elapsed()) {
            if let Some(ticket) = self.next_far(session) {
                batch.attempt(self, ticket, &mut upload);
            }
        }
        batch
    }

    // Drain a ready result if it covers a missing border or blocks the single mesher slot ahead of one.
    fn reserve_far(&self, session: &mut Session) -> bool {
        let staged = self.staged.keys().find_map(|t| match t {
            Ticket::Far { tile, .. } => Some(*tile),
            _ => None,
        });
        let view = &session.model.distant;
        let border = self.near.pending() > 0
            && staged
                .iter()
                .chain(&view.dirty)
                .any(|&tile| on_border(tile, view.center));
        (border || !self.display.fallback().is_empty())
            && (staged.is_some()
                || session
                    .distant_mesher
                    .peek_key(&mut session.model, session.generation)
                    .is_some())
    }

    // Empty meshes also need display ownership. Anchor-only refreshes already have a resident ticket.
    fn stage_mesh(&mut self, ticket: Ticket, data: Geometry) -> Result<(), StageError> {
        self.display.stage(ticket, data.vertices())?;
        self.staged.insert(ticket, data);
        Ok(())
    }

    fn next_near(&mut self, session: &Session, submitted: &[Ticket]) -> Option<Ticket> {
        if let Some(&retry) = self
            .staged
            .keys()
            .find(|t| matches!(t, Ticket::Near { .. }) && !submitted.contains(t))
        {
            return Some(retry);
        }
        let result = self.near.take(&session.model, session.generation)?;
        let origin = result.origin;
        let &ticket = self.display.near_targets().get(&origin)?;
        if result.anchors_only {
            if !self.refresh.contains(&origin) {
                return None;
            }
            self.staged.insert(ticket, Geometry::near(result));
        } else {
            self.refresh.remove(&origin);
            self.stage_mesh(ticket, Geometry::near(result)).ok()?;
        }
        Some(ticket)
    }

    fn next_far(&mut self, session: &mut Session) -> Option<Ticket> {
        let far_ticket = |t: &Ticket| matches!(t, Ticket::Far { .. });
        let waiting = self.staged.keys().any(far_ticket);
        let mesher = &mut session.distant_mesher;
        let model = &mut session.model;
        let generation = session.generation;
        if waiting {
            let plan = self.display.uploads(MAX_ATTEMPTS + 1);
            if let Some(ticket) = plan.tickets.into_iter().find(far_ticket) {
                return Some(ticket);
            }
            // Hold one capacity-blocked result. Prioritize coarse layers that free space in the single-slot Mesher.
            let tile = plan.prioritize?;
            if mesher.peek_key(model, generation).map(|k| k.tile) != Some(tile) {
                mesher.prioritize(model, generation, tile);
                return None;
            }
        }
        self.stage_far(mesher.take(model, generation)?)?;
        self.display
            .uploads(MAX_ATTEMPTS + 1)
            .tickets
            .into_iter()
            .find(far_ticket)
    }

    pub(super) fn stage_far(&mut self, result: ReadyMesh) -> Option<()> {
        let k = result.key;
        let ticket = Ticket::Far {
            network: Network {
                session: k.generation,
                epoch: k.epoch,
            },
            tile: k.tile,
            version: Version {
                revision: k.revision,
                mesh_revision: k.mesh_revision,
            },
        };
        let data = Geometry::Far {
            mesh: result.mesh,
            effective_stride: result.effective_stride,
        };
        match self.stage_mesh(ticket, data) {
            Ok(()) => Some(()),
            Err(StageError::Duplicate | StageError::Stale) => None,
            Err(StageError::OverBudget) => {
                // Complete handoff even after near submissions and releases in the same frame.
                self.far_error = Some("distant mesh exceeds vertex limit");
                None
            }
        }
    }
}
