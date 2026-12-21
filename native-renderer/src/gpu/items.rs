//! 地面散落物和公共遗物。宿主每次发布后更新，编码只读已交接的版本。
use super::{Faults, Renderer};
use crate::{ground::Ground, miniatures::Key, Projection};
use anyhow::{ensure, Result};
use std::collections::{hash_map::Entry, HashMap};
use wgpu::{self as w, util::DeviceExt, BufferUsages as B};

mod cache;
mod mesh;
#[cfg(test)]
mod tests;

use cache::{Cache, Row, Upload};
use mesh::Mesh;

/// 本次交接统计。writes 按实例行计，释放按撤下的缓冲批次和网格计。
#[derive(Debug, Default)]
pub struct ItemUploads {
    pub drops: usize,
    pub bags: usize,
    pub drop_batches: usize,
    pub drop_writes: usize,
    pub bag_writes: usize,
    pub removals: usize,
    pub released_batches: usize,
    pub uploaded_meshes: usize,
    pub released_meshes: usize,
}

impl ItemUploads {
    pub fn instance_bytes(&self) -> usize {
        (self.drop_writes + self.bag_writes) * size_of::<Row>()
    }
}

/// 已编码的索引绘制。被遮挡或视口以外的实例也计入。
#[derive(Debug, Default)]
pub struct ItemDraws {
    pub calls: usize,
    pub drops: usize,
    pub bags: usize,
}

pub(super) struct Items {
    pipeline: mesh::Pipeline,
    cache: Cache<w::Buffer>,
    meshes: HashMap<Key, Mesh>,
}

struct Writer<'a> {
    device: &'a w::Device,
    queue: &'a w::Queue,
    faults: &'a Faults,
}

impl Upload for Writer<'_> {
    type Buffer = w::Buffer;

    fn create(&self, rows: &[Row]) -> Result<w::Buffer> {
        self.faults.check()?;
        let contents = bytemuck::cast_slice(rows);
        ensure!(!rows.is_empty() && contents.len() as u64 <= self.device.limits().max_buffer_size);
        let mut usage = B::VERTEX | B::COPY_DST;
        if cfg!(test) {
            usage |= B::COPY_SRC;
        }
        let buffer = self
            .device
            .create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some("地面实例"),
                contents,
                usage,
            });
        self.faults.check()?;
        Ok(buffer)
    }

    fn write(&self, buffer: &w::Buffer, index: usize, value: Row) -> Result<()> {
        self.faults.check()?;
        let offset = (index * size_of::<Row>()) as u64;
        self.queue
            .write_buffer(buffer, offset, bytemuck::bytes_of(&value));
        self.faults.check()
    }
}

impl Renderer {
    /// 每次 tick 后更新同一 Host 的 Ground。取得可绘制纹理后再交接，离开世界即使跳绘也交接空投影。
    /// v6 取启动配置。换控制器或设备时先 reset，再用新设备完整交接。
    pub fn update_items(&mut self, ground: &Ground, v6: bool, seconds: f64) -> Result<ItemUploads> {
        let writer = Writer {
            device: &self.device,
            queue: &self.queue,
            faults: &self.faults,
        };
        let result = self.items.sync(ground, v6, seconds, &writer);
        if result.is_err() {
            self.items.clear();
        }
        result
    }
}

impl Items {
    pub(super) fn new(device: &w::Device, format: w::TextureFormat) -> Self {
        Self {
            pipeline: mesh::Pipeline::new(device, format),
            cache: Cache::default(),
            meshes: HashMap::new(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.cache = Cache::default();
        self.meshes.clear();
    }

    fn sync(
        &mut self,
        ground: &Ground,
        v6: bool,
        seconds: f64,
        writer: &Writer<'_>,
    ) -> Result<ItemUploads> {
        writer.faults.check()?;
        let mut stats = self.cache.sync(ground, v6, seconds, writer)?;
        if stats.released_batches != 0 {
            let before = self.meshes.len();
            self.meshes
                .retain(|key, _| self.cache.batches().any(|b| b.model.key == *key));
            stats.released_meshes = before - self.meshes.len();
        }
        for batch in self.cache.batches() {
            if let Entry::Vacant(slot) = self.meshes.entry(batch.model.key) {
                slot.insert(self.pipeline.upload(writer.device, batch.model));
                writer.faults.check()?;
                stats.uploaded_meshes += 1;
            }
        }
        writer.faults.check()?;
        Ok(stats)
    }

    pub(super) fn draw(
        &self,
        pass: &mut w::RenderPass<'_>,
        queue: &w::Queue,
        projection: &Projection,
        seconds: f64,
    ) -> ItemDraws {
        let mut draws = ItemDraws::default();
        pass.set_pipeline(&self.pipeline.render);
        for mesh in self.meshes.values() {
            mesh.prepare(queue, projection, seconds);
        }
        for batch in self.cache.batches() {
            let mesh = &self.meshes[&batch.model.key];
            let count = batch.rows.len();
            mesh.draw(pass, &batch.buffer, count as u32);
            draws.calls += 1;
            if batch.model.key == Key::Remains {
                draws.bags += count;
            } else {
                draws.drops += count;
            }
        }
        draws
    }
}
