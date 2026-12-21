use crate::{packet::Packet, Bounds, Packed};
use anyhow::{ensure, Result};
use exa_native_client::{
    terrain::{Changes, Frame, Geometry, Groups, Ticket},
    Controller,
};
use std::{collections::BTreeMap, ops::Range};

pub struct Surface<'a, B> {
    pub ticket: Ticket,
    pub bounds: Bounds,
    pub buffer: &'a B,
    pub solid: Range<u32>,
    pub water: Range<u32>,
}

/// 一份缓存对应一个控制器和一台设备。空结果也占有票据。
pub struct Terrain<B> {
    resident: BTreeMap<Ticket, Packet<B>>,
    visible: Vec<(Ticket, bool)>,
}

impl<B> Default for Terrain<B> {
    fn default() -> Self {
        Self {
            resident: BTreeMap::new(),
            visible: Vec::new(),
        }
    }
}

impl<B> Terrain<B> {
    pub fn residents(&self) -> usize {
        self.resident.len()
    }

    pub fn surfaces(&self) -> impl Iterator<Item = Surface<'_, B>> {
        self.visible.iter().filter_map(|&(ticket, _)| {
            let p = &self.resident[&ticket];
            Some(Surface {
                ticket,
                bounds: p.bounds,
                buffer: p.buffer.as_ref()?,
                solid: 0..p.split,
                water: p.split..p.count,
            })
        })
    }

    pub fn anchors(&self) -> impl Iterator<Item = (Ticket, &Groups)> {
        self.visible
            .iter()
            .filter(|(_, show)| *show)
            .map(|&(t, _)| (t, &self.resident[&t].anchors))
            .filter(|(_, groups)| !groups.is_empty())
    }

    pub fn reset(&mut self, game: &mut Controller) {
        self.visible.clear();
        self.resident.clear();
        game.terrain_device_lost();
    }

    /// write 只在完整非空票据上调用一次，返回可随本帧使用的缓冲。
    pub fn update<'a>(
        &mut self,
        game: &'a mut Controller,
        mut write: impl FnMut(&[Packed]) -> Result<B>,
    ) -> Result<Frame<'a>> {
        let mut pending = BTreeMap::new();
        let mut failure = None;
        let frame = game
            .update_terrain(|ticket, data| {
                if failure.is_some() {
                    return false;
                }
                match self.prepare(ticket, data, &mut pending, &mut write) {
                    Ok(()) => true,
                    Err(e) => {
                        failure = Some(e);
                        false
                    }
                }
            })
            .map_err(anyhow::Error::msg)?;
        self.publish(
            &frame.changes,
            pending,
            frame
                .visible()
                .map(|r| (r.ticket, r.vertices, frame.anchors_visible(r.ticket))),
        )?;
        if let Some(e) = failure {
            return Err(e);
        }
        if let Some(msg) = frame.near_error.or(frame.far_error) {
            anyhow::bail!("{msg}");
        }
        Ok(frame)
    }

    fn prepare(
        &mut self,
        ticket: Ticket,
        data: &Geometry,
        pending: &mut BTreeMap<Ticket, Packet<B>>,
        write: impl FnOnce(&[Packed]) -> Result<B>,
    ) -> Result<()> {
        if let Geometry::Anchors(groups) = data {
            let Some(p) = self.resident.get_mut(&ticket) else {
                anyhow::bail!("锚点对应的资源已失效");
            };
            p.anchors.clone_from(groups);
        } else {
            pending.insert(ticket, Packet::upload(data, write)?);
        }
        Ok(())
    }

    fn publish(
        &mut self,
        changes: &Changes,
        mut pending: BTreeMap<Ticket, Packet<B>>,
        visible: impl IntoIterator<Item = (Ticket, usize, bool)>,
    ) -> Result<()> {
        // 改签和撤销仅作用于调度器的待交接数据。未获 installed 的本帧结果
        // 随 pending 销毁，不能把旧缓冲改名交给新票据。
        for &t in &changes.installed {
            let Some(packet) = pending.remove(&t) else {
                anyhow::bail!("票据未上传 {t:?}");
            };
            self.resident.insert(t, packet);
        }
        self.visible.clear();
        for (ticket, count, anchors) in visible {
            ensure!(
                !changes.released.contains(&ticket)
                    && self.resident.get(&ticket).map(|p| p.count as usize) == Some(count),
                "可见票据与缓存不一致 {ticket:?}"
            );
            self.visible.push((ticket, anchors));
        }
        // 包括卸载后仍可见的回退段及隐藏的父层，只按明确释放回收。
        for t in &changes.released {
            self.resident.remove(t);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
