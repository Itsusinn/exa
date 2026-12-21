//! 桌面持有当前发布，设备持有已上传版本。跳绘期间仅撤下失效世界。
use anyhow::{ensure, Context, Result};
use exa_native_client::{settings::Startup, Frame};
use exa_native_renderer::{
    gpu::{ItemDraws, ItemUploads},
    ground::{Ground, Work},
};
use std::time::Instant;

#[cfg(test)]
mod tests;

pub struct GroundScene {
    projection: Ground,
    v6: bool,
    start: Instant,
    seconds: f64,
    uploaded: Option<ItemUploads>,
    encoded: Option<ItemDraws>,
}

impl GroundScene {
    pub fn new(startup: &Startup, start: Instant) -> Self {
        Self {
            projection: Ground::default(),
            v6: startup.features.v6,
            start,
            seconds: 0.,
            uploaded: None,
            encoded: None,
        }
    }

    /// 撤销本帧交接记录。设备重建后仍能用同一份发布完整上传。
    pub fn invalidate(&mut self) {
        self.uploaded = None;
        self.encoded = None;
    }

    /// 每次控制器 tick 后调用，包含最小化、暂停页、断开和退出。
    pub fn tick(&mut self, frame: &Frame<'_>, now: Instant) -> Work {
        self.invalidate();
        // 批绘使用全局时间。单件的出现时刻由渲染器在首次成功交接时记下。
        self.seconds = self
            .seconds
            .max(now.saturating_duration_since(self.start).as_secs_f64());
        self.projection.update(frame)
    }

    pub fn projection(&self) -> &Ground {
        &self.projection
    }

    pub fn seconds(&self) -> f64 {
        self.seconds
    }

    /// 每次 tick 后和取得纹理后各检查一次。离开世界立即撤下旧资源，
    /// 有世界时等取得纹理再写队列，避免最小化期间积压未提交的写入。
    pub fn upload(
        &mut self,
        acquired: bool,
        update: impl FnOnce(&Ground, bool, f64) -> Result<ItemUploads>,
    ) -> Result<()> {
        if self.uploaded.is_some() || (!acquired && self.projection.published()) {
            return Ok(());
        }
        let work = update(&self.projection, self.v6, self.seconds).context("更新地面物件失败")?;
        ensure!(
            (work.drops, work.bags) == (self.projection.len(), self.projection.remains().len()),
            "地面物件上传数量与当前发布不符"
        );
        self.uploaded = Some(work);
        Ok(())
    }

    pub fn record(&mut self, draws: ItemDraws) -> Result<()> {
        self.encoded = None;
        let work = self.uploaded.as_ref().context("地面物件尚未交接")?;
        ensure!(
            (draws.drops, draws.bags) == (work.drops, work.bags),
            "地面物件绘制数量与当前上传不符"
        );
        self.encoded = Some(draws);
        Ok(())
    }

    /// 供呈现回调核对同一帧的发布位置和工作量。编码数不表示可见或 GPU 完成。
    pub fn stats(&self) -> Option<(&ItemUploads, &ItemDraws)> {
        Some((self.uploaded.as_ref()?, self.encoded.as_ref()?))
    }
}
