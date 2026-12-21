//! Update live terrain after the session step each frame. The window retains resources by ticket.
//! Upload callbacks synchronously acknowledge only drawable resources. Return false on delay, cancellation or device error.
//! Retain no borrows or stale callbacks. Submission does not imply GPU completion.
use exa_client::{
    mesh::Mesh,
    presentation::near::{Near, Output, SolidFaces},
    session::{Model, Session},
};
use exa_render_replay::coverage::{Display, Snapshot, StageError, Version};
pub use exa_render_replay::{
    coverage::{Changes, Network, Report, Resident, Section, Ticket, Work},
    Coverage,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

mod sync;
#[cfg(test)]
mod tests;

const BUDGET: Duration = Duration::from_millis(2);

pub type Groups = Vec<(&'static str, Vec<[f32; 3]>)>;

pub enum Geometry {
    Near {
        solid: SolidFaces,
        water: Mesh,
        anchors: Groups,
    },
    /// Update vegetation only on resident tickets while preserving solids and water.
    Anchors(Groups),
    Far {
        mesh: Mesh,
        effective_stride: u16,
    },
}

impl Geometry {
    fn near(output: Output) -> Self {
        let anchors = output
            .anchors
            .into_groups()
            .map(|(name, points)| (name, points.collect()))
            .collect();
        if output.anchors_only {
            Self::Anchors(anchors)
        } else {
            Self::Near {
                solid: output.solid,
                water: output.water,
                anchors,
            }
        }
    }

    /// Charge expanded vertices against fallback and distance limits. Acknowledge empty meshes too.
    pub fn vertices(&self) -> usize {
        match self {
            Self::Near { solid, water, .. } => solid.faces.len() * 6 + water.vertices.len(),
            Self::Far { mesh, .. } => mesh.vertices.len(),
            Self::Anchors(_) => 0,
        }
    }
}

#[derive(Default)]
pub(crate) struct Terrain {
    start: Option<Instant>,
    display: Display,
    network: Network,
    revision: u64,
    near: Near,
    equipment: u64,
    bounds: BTreeSet<(Section, Section)>,
    refresh: BTreeSet<Section>,
    staged: BTreeMap<Ticket, Geometry>,
    rebuild: bool,
    far_error: Option<&'static str>,
}

#[must_use = "take installed resources, switch the visible set, then process releases"]
pub struct Frame<'a> {
    scene: &'a Terrain,
    pub changes: Changes,
    pub work: Work,
    pub network: Option<Network>,
    pub attempts: usize,
    pub near_error: Option<&'a str>,
    pub far_error: Option<&'a str>,
}

impl Frame<'_> {
    /// Includes empty results and temporary fallback. Destroy only released entries since hidden parents still own resources.
    pub fn visible(&self) -> impl Iterator<Item = &Resident> {
        self.scene.display.visible()
    }

    /// Hide stale vegetation during unload fallback, edits and equipment changes.
    pub fn anchors_visible(&self, ticket: Ticket) -> bool {
        let Ticket::Near { origin, .. } = ticket else {
            return false;
        };
        self.scene.display.near_targets().get(&origin) == Some(&ticket)
            && !self.scene.refresh.contains(&origin)
    }

    pub fn near_columns(&self) -> usize {
        self.scene.display.cut().near_columns.len()
    }

    pub fn near_current(&self) -> usize {
        let d = &self.scene.display;
        d.near()
            .iter()
            .filter(|(p, r)| d.near_targets().get(*p) == Some(&r.ticket))
            .count()
    }

    /// Offline roaming has no distance plan. Collect statistics on demand to avoid scanning static forests.
    pub fn coverage(&self) -> Option<Report> {
        self.network.map(|_| self.scene.display.report(self.work))
    }
}

fn on_border(tile: exa_protocol::DistantTileKey, center: [i32; 2]) -> bool {
    use exa_protocol::{CHUNK_EDGE, FAR_FINE_RADIUS, VIEW_RADIUS};
    if tile.stride != 1 {
        return false;
    }
    let [x, z] = tile.origin.map(|v| v.div_euclid(CHUNK_EDGE));
    let radius = x.abs_diff(center[0]).max(z.abs_diff(center[1]));
    radius > VIEW_RADIUS as u32 && radius <= FAR_FINE_RADIUS as u32
}

impl Terrain {
    pub(crate) fn device_lost(&mut self) {
        self.rebuild = true;
    }

    pub(crate) fn update<'a>(
        &'a mut self,
        session: &'a mut Session,
        mut upload: impl FnMut(Ticket, &Geometry) -> bool,
    ) -> Result<Frame<'a>, &'static str> {
        let start = Instant::now();
        let now = start
            .duration_since(*self.start.get_or_insert(start))
            .as_millis() as u64;
        let mut changes = self.sync(session, now)?;
        let mut attempts = 0;
        let mut submitted = Vec::new();
        if self.network.session != 0 {
            let far = &mut session.distant_mesher;
            far.set_fallback_columns(self.display.fallback_priority().into_iter());
            // Keep the first slot for near geometry. Drain a ready far result when it
            // covers a missing border or blocks the single mesher slot ahead of one.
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
            let reserve = (border || !self.display.fallback().is_empty())
                && (staged.is_some()
                    || far
                        .peek_key(&mut session.model, session.generation)
                        .is_some());
            let limit = if reserve { 1 } else { 2 };
            let mut retry = false;
            while attempts < limit && (attempts == 0 || start.elapsed() < BUDGET) {
                let Some(ticket) = self.next_near(session, &submitted) else {
                    break;
                };
                attempts += 1;
                let data = &self.staged[&ticket];
                if !upload(ticket, data) {
                    retry = true;
                    break;
                }
                if let Geometry::Anchors(_) = data {
                    self.staged.remove(&ticket);
                    if let Ticket::Near { origin, .. } = ticket {
                        self.refresh.remove(&origin);
                    }
                } else {
                    submitted.push(ticket);
                }
            }
            // Pending near retries use one slot without duplicating jobs or anchor scheduling.
            if !retry {
                self.near.schedule(
                    &session.model,
                    session.model.body.position,
                    self.refresh.iter().copied(),
                );
            }
            if attempts == 0 || (attempts < 2 && start.elapsed() < BUDGET) {
                if let Some(ticket) = self.next_far(session) {
                    attempts += 1;
                    if upload(ticket, &self.staged[&ticket]) {
                        submitted.push(ticket);
                    }
                }
            }
        }
        let done = self.display.complete(submitted, now);
        for t in &done.installed {
            self.staged.remove(t);
        }
        changes.installed = done.installed;
        changes.released.extend(done.released);
        let far = &session.distant_mesher;
        let work = Work {
            near_pending: self.near.pending()
                + self.refresh.len()
                + self
                    .display
                    .ready()
                    .keys()
                    .filter(|t| matches!(t, Ticket::Near { .. }))
                    .count(),
            far_pending: session.model.distant.dirty.len(),
            in_flight: self.near.outstanding() + usize::from(far.in_flight()),
            ready: self.near.ready() + usize::from(far.ready()),
        };
        Ok(Frame {
            scene: self,
            changes,
            work,
            network: (session.model.distant.epoch != 0 && self.network.session != 0)
                .then_some(self.network),
            attempts,
            near_error: self.near.error(),
            far_error: far.error().or(self.far_error),
        })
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
        } else {
            self.refresh.remove(&origin);
        }
        let data = Geometry::near(result);
        if !matches!(data, Geometry::Anchors(_)) {
            self.display.stage(ticket, data.vertices()).ok()?;
        }
        self.staged.insert(ticket, data);
        Some(ticket)
    }

    fn next_far(&mut self, session: &mut Session) -> Option<Ticket> {
        // Take at most one far result within the shared frame budget.
        let far_ticket = |t: &Ticket| matches!(t, Ticket::Far { .. });
        let waiting = self.staged.keys().any(far_ticket);
        let mesher = &mut session.distant_mesher;
        let model = &mut session.model;
        let generation = session.generation;
        if waiting {
            let plan = self.display.uploads(3);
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
        let result = mesher.take(model, generation)?;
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
        match self.display.stage(ticket, result.mesh.vertices.len()) {
            Ok(()) => {
                self.staged.insert(
                    ticket,
                    Geometry::Far {
                        mesh: result.mesh,
                        effective_stride: result.effective_stride,
                    },
                );
                self.display.uploads(3).tickets.into_iter().find(far_ticket)
            }
            Err(StageError::Duplicate | StageError::Stale) => None,
            Err(StageError::OverBudget) => {
                // Complete handoff even after near submissions and releases in the same frame.
                self.far_error = Some("distant mesh exceeds vertex limit");
                None
            }
        }
    }
}
