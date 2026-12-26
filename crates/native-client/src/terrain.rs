//! Update live terrain after the session step each frame. The window retains resources by ticket.
//! Upload callbacks synchronously acknowledge only drawable resources. Return false on delay, cancellation or device error.
//! Retain no borrows or stale callbacks. Submission does not imply GPU completion.
use exa_client::{
    mesh::{Mesh, TerrainMesh},
    presentation::near::{AnchorOcclusion, Near, Output, SolidFaces},
    session::{Model, Session},
};
use exa_render_replay::coverage::{Display, Snapshot, Version};
pub use exa_render_replay::{
    coverage::{Changes, Network, Report, Resident, Section, Ticket, Work},
    Coverage,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

mod sync;
#[cfg(test)]
mod tests;
mod upload;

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
        mesh: TerrainMesh,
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
            Self::Far { mesh, .. } => mesh.vertex_count(),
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
    occlusion: AnchorOcclusion,
    refresh: BTreeSet<Section>,
    staged: BTreeMap<Ticket, Geometry>,
    rebuild: bool,
    far_error: Option<&'static str>,
}

#[must_use = "take installed resources, switch the visible set, then process releases"]
pub struct Frame<'a> {
    scene: &'a Terrain,
    model: &'a Model,
    demo: bool,
    far_in_flight: bool,
    far_ready: bool,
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

    /// Only the current acknowledged mesh may seed secondary lighting.
    /// A stale or distant ticket must not read replacement voxel data.
    pub fn section_cells(&self, ticket: Ticket) -> Option<Vec<u8>> {
        let Ticket::Near { origin, .. } = ticket else {
            return None;
        };
        let display = &self.scene.display;
        if display.near_targets().get(&origin) != Some(&ticket)
            || display.near().get(&origin)?.ticket != ticket
        {
            return None;
        }
        self.model
            .terrain
            .blocks
            .contains_key(&origin)
            .then(|| self.model.terrain.chunk(origin))
    }

    /// Include empty sections. Do not include fallback or distant surfaces.
    pub fn near_sections(&self) -> impl Iterator<Item = &Resident> {
        self.scene.display.near().values()
    }

    /// A previous cut can still be present when the new position arrives.
    /// Check the full extent around the feet, not just the number of columns.
    pub fn destination_ready(&self) -> bool {
        use exa_protocol::{NearColumns, CHUNK_EDGE, SECTIONS_PER_COLUMN, WORLD_SIZE};
        if !self.model.ready || self.work.near_pending != 0 || self.near_error.is_some() {
            return false;
        }
        let [xs, zs] = if self.demo {
            [0..WORLD_SIZE[0] / CHUNK_EDGE, 0..WORLD_SIZE[2] / CHUNK_EDGE]
        } else {
            let Some(view) = NearColumns::at(self.model.body.position) else {
                return false;
            };
            if self.network.is_none() {
                return false;
            }
            view.ranges()
        };
        let columns = xs.len() * zs.len();
        let count = columns * SECTIONS_PER_COLUMN;
        let display = &self.scene.display;
        let near = display.near();
        if near.len() != count
            || self.model.terrain.blocks.len() != count
            || display.near_targets().len() != count
            || self.near_columns() != columns
            || !near.values().any(|r| r.vertices > 0)
        {
            return false;
        }
        // Unique aligned keys inside the full extent cover all eight heights.
        near.iter().all(|(&origin, r)| {
            let [x, y, z] = origin.map(|n| n.div_euclid(CHUNK_EDGE));
            xs.contains(&x)
                && zs.contains(&z)
                && (0..SECTIONS_PER_COLUMN as i32).contains(&y)
                && origin.into_iter().all(|v| v.rem_euclid(CHUNK_EDGE) == 0)
                && display.near_targets().get(&origin) == Some(&r.ticket)
                && self.model.terrain.blocks.contains_key(&origin)
        })
    }

    /// Offline roaming has no distance plan. Collect statistics on demand to avoid scanning static forests.
    pub fn coverage(&self) -> Option<Report> {
        self.network.map(|_| self.scene.display.report(self.work))
    }

    /// Snapshot the current display cut, including unfinished work. A screenshot never forces completion.
    pub fn capture_distant(&self) -> serde_json::Value {
        let report = self.coverage();
        let count = |get: fn(&Report) -> usize| report.as_ref().map_or(0, get);
        let columns = count(|r| r.columns_total);
        let covered = count(|r| r.covered_columns);
        let ratio = if columns == 0 {
            0.0
        } else {
            covered as f64 / columns as f64
        };
        serde_json::json!({
            "tiles": self.model.distant.tiles.len(),
            "nodes": count(|r| r.nodes),
            "wanted": count(|r| r.wanted),
            "uploaded": count(|r| r.uploaded),
            "roots_covered": count(|r| r.roots_covered),
            "roots_total": count(|r| r.roots_total),
            "coverage_ratio": ratio,
            "pending": self.work.far_pending,
            "in_flight": usize::from(self.far_in_flight),
            "ready": usize::from(self.far_ready),
            "full": report.as_ref().is_some_and(|r| r.level == Some(Coverage::Full)),
            "outdated": count(|r| r.outdated),
            "vertices": count(|r| r.vertices),
            "loaded_sections": self.model.terrain.blocks.len(),
            "near_current": self.near_current(),
            "guard_current": count(|r| r.guard_current),
            "covered_columns": covered,
            "columns_total": columns,
            "staged": count(|r| r.staged)
        })
    }
}

impl Terrain {
    pub(crate) fn device_lost(&mut self) {
        self.rebuild = true;
    }

    pub(crate) fn update<'a>(
        &'a mut self,
        session: &'a mut Session,
        upload: impl FnMut(Ticket, &Geometry) -> bool,
    ) -> Result<Frame<'a>, &'static str> {
        let start = Instant::now();
        let now = start
            .duration_since(*self.start.get_or_insert(start))
            .as_millis() as u64;
        let mut changes = self.sync(session, now)?;
        let batch = self.upload_frame(session, || start.elapsed(), upload);
        let attempts = batch.complete(self, &mut changes, now);
        Ok(self.frame(session, changes, attempts))
    }

    fn frame<'a>(&'a self, session: &'a Session, changes: Changes, attempts: usize) -> Frame<'a> {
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
        Frame {
            scene: self,
            model: &session.model,
            demo: session.demo(),
            far_in_flight: far.in_flight(),
            far_ready: far.ready(),
            changes,
            work,
            network: (session.model.distant.epoch != 0 && self.network.session != 0)
                .then_some(self.network),
            attempts,
            near_error: self.near.error(),
            far_error: far.error().or(self.far_error),
        }
    }
}
