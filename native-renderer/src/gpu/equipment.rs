//! 设备按共享网格批绘。静态部件与动态附件各自跟踪槽位，预览独立换代。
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

use batches::{Layer, Scene};
use paint::Painter;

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
    /// 每台图形设备安装一次，复用宿主已解码的部件。再次安装会撤销全部旧实例。
    pub fn install_equipment(&mut self, library: Arc<Library>) -> Result<()> {
        self.equipment = None;
        self.faults.check()?;
        let painter = Painter::new(&self.device, self.format);
        self.faults.check()?;
        self.equipment = Some(Equipment {
            library,
            painter,
            scene: Scene::default(),
        });
        Ok(())
    }

    /// 断线或回菜单也须交接空场景。失败后不绘制残留，下一次自动全量重建。
    pub fn update_equipment(&mut self, f: &Facility, v5: bool) -> Result<EquipmentUploads> {
        let state = self.equipment.as_mut().context("尚未安装工业部件")?;
        let mut stats = EquipmentUploads::default();
        let result = (|| {
            self.faults.check()?;
            if state.scene.sync(f, &state.library, v5, &mut stats)? {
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

    /// 返回设备 ID、世界原点及局部仪表标签。标签随设备一同撤下。
    pub fn equipment_labels(&self) -> impl Iterator<Item = (u64, Vec3, &[Label])> {
        self.equipment.iter().flat_map(|s| {
            s.scene
                .labels
                .iter()
                .map(|(&id, (at, text))| (id, *at, text.as_slice()))
        })
    }
}

impl Equipment {
    pub(super) fn clear(&mut self) {
        self.scene = Scene::default();
        self.painter.clear();
    }

    pub(super) fn draw(
        &self,
        pass: &mut w::RenderPass<'_>,
        queue: &w::Queue,
        projection: &Projection,
    ) -> EquipmentDraws {
        self.painter.draw(pass, queue, projection, &self.scene)
    }
}
