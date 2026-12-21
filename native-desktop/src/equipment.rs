//! 工业部件随应用解码一次。渲染器独占实例版本，只有取得窗口纹理后才交接。
use anyhow::{ensure, Context, Result};
use exa_native_client::Controller;
use exa_native_renderer::{components::Library, facility::Facility, gpu::EquipmentUploads};
use std::{
    sync::{
        mpsc::{self, Receiver, TryRecvError},
        Arc,
    },
    thread,
};

#[cfg(test)]
mod tests;

pub struct Equipment {
    facility: Facility,
    pending: Option<Receiver<Result<Library>>>,
    library: Option<Arc<Library>>,
    installed: bool,
    v5: bool,
}

impl Equipment {
    pub fn new(v5: bool) -> Result<Self> {
        Self::start(v5, Library::load)
    }

    fn start(v5: bool, load: impl FnOnce() -> Result<Library> + Send + 'static) -> Result<Self> {
        let (send, receive) = mpsc::sync_channel(1);
        // 线程只读内嵌数据，不持有窗口、设备或会话。退出时丢弃接收端即可。
        thread::Builder::new()
            .name("exa-equipment".into())
            .spawn(move || {
                let _ = send.send(load());
            })
            .context("无法启动工业部件解码线程")?;
        Ok(Self {
            facility: Facility::default(),
            pending: Some(receive),
            library: None,
            installed: false,
            v5,
        })
    }

    pub fn new_device(&mut self) {
        self.installed = false;
    }

    pub fn tick(&mut self, game: &Controller) -> Result<()> {
        self.facility.update(game).context("同步工业场景失败")?;
        if let Some(job) = &self.pending {
            let result = match job.try_recv() {
                Err(TryRecvError::Empty) => return Ok(()),
                result => result,
            };
            self.pending = None;
            let library = result
                .context("工业部件解码线程提前退出")?
                .context("内嵌工业部件解码失败")?;
            self.library = Some(Arc::new(library));
        }
        Ok(())
    }

    /// 仅在取得表面后调用。加载中仍可绘制其他图层，失败交给窗口的错误退出流程。
    pub fn upload(
        &mut self,
        update: impl FnOnce(Option<Arc<Library>>, &Facility, bool) -> Result<EquipmentUploads>,
    ) -> Result<Option<EquipmentUploads>> {
        let Some(library) = &self.library else {
            return Ok(None);
        };
        let install = !self.installed;
        let work = update(install.then(|| library.clone()), &self.facility, self.v5)
            .context("交接工业场景失败")?;
        ensure!(
            work.devices == self.facility.devices().len(),
            "工业设备交接数量与当前发布不符"
        );
        if install {
            eprintln!(
                "已安装工业部件 {} 个，V5 {}",
                library.components.len(),
                self.v5
            );
            self.installed = true;
        }
        Ok(Some(work))
    }
}
