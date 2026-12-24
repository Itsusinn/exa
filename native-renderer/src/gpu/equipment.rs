//! Batch devices by shared mesh. Track static and dynamic slots separately and replace previews independently.
use super::{Faults, Renderer, DEPTH};
use crate::{
    components::Library,
    facility::{Devices, Facility, Overlay, Revision},
    fittings::{self, Label},
    machinery::{self, Mesh, Model, Shape},
    Projection,
};
use anyhow::{ensure, Context, Result};
use exa_protocol::MAX_EQUIPMENT;
use glam::{Mat3, Vec3};
use std::{collections::HashMap, sync::Arc};
use wgpu::{self as w, util::DeviceExt, BufferUsages as B};

mod batches;
mod paint;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::gallery;

use batches::{Layer, Scene};
use paint::Painter;
pub(super) use paint::{pipelines, BUFFERS};

#[derive(Default, Debug)]
pub struct EquipmentUploads {
    pub devices: usize,
    pub models_built: usize,
    pub devices_changed: usize,
    pub overlay_changed: bool,
    pub meshes: usize,
    pub mesh_bytes: usize,
    pub writes: usize,
    pub instance_bytes: usize,
}

#[derive(Default, Debug)]
pub struct EquipmentDraws {
    pub solid_calls: usize,
    pub solid_parts: usize,
    pub preview_calls: usize,
    pub preview_parts: usize,
}

pub(super) struct Equipment {
    library: Arc<Library>,
    painter: Painter,
    scene: Scene,
}

impl Renderer {
    /// Install decoded parts once per device. Reinstalling invalidates all previous instances.
    pub fn install_equipment(&mut self, library: Arc<Library>) -> Result<()> {
        self.equipment = None;
        self.faults.check()?;
        let painter = Painter::new(&self.device);
        self.faults.check()?;
        self.equipment = Some(Equipment {
            library,
            painter,
            scene: Scene::default(),
        });
        Ok(())
    }

    /// Publish an empty scene on disconnect or menu return. On failure hide stale draws and rebuild on the next update.
    pub fn update_equipment(&mut self, f: &Facility, v5: bool) -> Result<EquipmentUploads> {
        self.update_equipment_at(f, v5, None)
    }

    /// Supply the current eye even on frames without device updates. Offscreen
    /// callers without a camera can explicitly request the full assembly.
    pub fn update_equipment_at(
        &mut self,
        f: &Facility,
        v5: bool,
        eye: Option<[f32; 3]>,
    ) -> Result<EquipmentUploads> {
        let state = self
            .equipment
            .as_mut()
            .context("industrial parts not installed")?;
        let mut stats = EquipmentUploads::default();
        let result = (|| {
            self.faults.check()?;
            let eye = eye.map(Vec3::from_array);
            ensure!(
                eye.is_none_or(|p| p.is_finite()),
                "Invalid instrument camera"
            );
            if state
                .scene
                .sync_at(f, &state.library, v5, eye, &mut stats)?
            {
                state.painter.upload(
                    &self.device,
                    &self.queue,
                    &self.faults,
                    &state.library,
                    &mut state.scene,
                    &mut stats,
                )?;
            }
            self.faults.check()
        })();
        if let Err(e) = result {
            state.clear();
            return Err(e);
        }
        Ok(stats)
    }

    /// Return device IDs, world origins and local meter labels. Remove labels with the device.
    pub fn equipment_labels(&self) -> impl Iterator<Item = (u64, Vec3, &[Label])> {
        self.equipment.iter().flat_map(|s| s.scene.labels())
    }
}

impl Equipment {
    pub(super) fn cast(&self, pass: &mut w::RenderPass<'_>, pipeline: &w::RenderPipeline) -> usize {
        self.painter.layer(pass, &self.scene.solid, pipeline).0
    }
    pub(super) fn clear(&mut self) {
        self.scene = Scene::default();
        self.painter.clear();
    }

    pub(super) fn preview(
        &self,
        pass: &mut w::RenderPass<'_>,
        pipeline: &w::RenderPipeline,
        stats: &mut EquipmentDraws,
    ) {
        self.painter
            .preview(pass, &self.scene.preview, pipeline, stats);
    }

    pub(super) fn draw(
        &self,
        pass: &mut w::RenderPass<'_>,
        queue: &w::Queue,
        pipelines: &[w::RenderPipeline; 2],
        projection: &Projection,
        light: &[f32; 12],
    ) -> EquipmentDraws {
        self.painter
            .draw(pass, queue, projection, &self.scene, pipelines, light)
    }
}
