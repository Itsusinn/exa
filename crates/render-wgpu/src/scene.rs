use crate::gpu::{Gpu, Mesh, Renderer};
use anyhow::{ensure, Context, Result};
use exa_render_scene::{Batch, Frame, Key, Package};
use exa_render_wgpu::{CoverageReport, Cut};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
pub struct Scene<'a> {
    live: BTreeMap<usize, Mesh<'a>>,
    visible: Vec<usize>,
}

#[derive(Serialize, Default)]
pub struct Audit {
    live: Vec<usize>,
    pub visible: Vec<usize>,
    meshes: usize,
    objects: usize,
    pub visible_objects: usize,
    pub gallery_instances: usize,
    gallery_triangles: usize,
    far_resources: usize,
    pub visible_triangles: usize,
    buffers: usize,
    buffer_bytes: u64,
    #[serde(flatten)]
    pub coverage: CoverageReport,
}

impl<'a> Scene<'a> {
    pub fn publish(
        &mut self,
        gpu: &Gpu,
        renderer: &Renderer,
        package: &Package,
        f: &Frame,
        b: &Batch,
        pending: Vec<Mesh<'a>>,
    ) -> Result<()> {
        for mesh in pending {
            ensure!(
                mesh.resource.session == f.session
                    && mesh.resource.network_epoch == f.network_epoch
            );
            ensure!(
                self.live.insert(mesh.id, mesh).is_none(),
                "duplicate upload"
            );
        }
        let mut unique = HashSet::new();
        for id in &b.visible {
            ensure!(
                unique.insert(id)
                    && self
                        .live
                        .get(id)
                        .is_some_and(|m| m.resource.session == f.session),
                "invalid selection"
            );
        }
        // Only this thread can observe the cut. Nothing is drawn until the audit succeeds.
        renderer.publish_camera(gpu, package, f);
        self.visible.clone_from(&b.visible);
        Ok(())
    }

    pub fn retire(&mut self, ids: &[usize]) -> Result<Vec<usize>> {
        ids.iter()
            .map(|id| {
                self.live
                    .remove(id)
                    .map(|m| m.id)
                    .context("unknown release")
            })
            .collect()
    }

    pub fn close(&mut self, ids: &[usize]) -> Result<Vec<usize>> {
        self.visible.clear();
        let closed = self.retire(ids)?;
        ensure!(
            self.live.is_empty() && closed == ids,
            "unreleased resources"
        );
        Ok(closed)
    }

    pub fn audit(&self, f: &Frame, b: &Batch, last: bool) -> Result<(Audit, Vec<&Mesh<'a>>)> {
        let mut audit = Audit::default();
        let mut far = HashSet::new();
        let mut far_indices = 0;
        for (&id, m) in &self.live {
            ensure!(
                m.id == id && m.resource.session == f.session,
                "stale resident"
            );
            audit.live.push(m.id);
            audit.meshes += usize::from(m.instances > 0);
            audit.objects += m.instances;
            let (buffers, bytes) = m.buffers();
            audit.buffers += buffers;
            audit.buffer_bytes += bytes;
            if let Key::Far { origin, stride, .. } = m.resource.key {
                ensure!(far.insert((origin, stride)), "duplicate distant resident");
                far_indices += m.triangles() * 3;
            }
        }
        audit.far_resources = far.len();
        ensure!(far_indices == b.coverage.vertices);
        let (audit, selected) = self.selection(b, audit, Some(f.center))?;
        audit
            .coverage
            .check(&b.coverage, if last { f.gate } else { None }, far.len())?;
        Ok((audit, selected))
    }

    pub fn observe(&self, b: &Batch) -> Result<(Audit, Vec<&Mesh<'a>>)> {
        self.selection(b, Audit::default(), None)
    }

    fn selection(
        &self,
        b: &Batch,
        mut audit: Audit,
        center: Option<[i32; 2]>,
    ) -> Result<(Audit, Vec<&Mesh<'a>>)> {
        let mut selected = Vec::new();
        let mut cut = Cut::default();
        for id in &self.visible {
            let mesh = self.live.get(id).context("released selected mesh")?;
            selected.push(mesh);
            audit.visible.push(mesh.id);
            let triangles = mesh.triangles();
            audit.visible_objects += mesh.instances;
            audit.visible_triangles += triangles * mesh.instances;
            if matches!(mesh.resource.key, Key::Gallery { .. }) {
                audit.gallery_instances += mesh.instances;
                audit.gallery_triangles += triangles * mesh.instances;
            } else if center.is_some() && !b.fallback.contains(id) {
                cut.add(mesh.id, &mesh.resource.key, triangles)?;
            }
        }
        ensure!(audit.visible == b.visible && audit.visible_triangles == b.visible_triangles);
        if audit.gallery_instances > 0 {
            ensure!(audit.gallery_instances == 24 && audit.gallery_triangles == 129280);
        }
        if let Some(center) = center {
            audit.coverage = cut.measure(center)?;
        }
        Ok((audit, selected))
    }
}
