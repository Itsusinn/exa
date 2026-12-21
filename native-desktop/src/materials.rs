//! 照片只依赖内嵌原件。应用持有一次解码任务，设备独占上传后的纹理。
use anyhow::{bail, Context, Result};
use exa_native_client::{input::Mode, settings::Features, Flow};
use exa_native_renderer::{
    gpu::{Draws, MaterialOptions},
    materials::Maps,
};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Instant,
};

#[cfg(feature = "window-check")]
mod audit;
#[cfg(feature = "window-check")]
pub use audit::FirstWorld;
#[cfg(test)]
mod tests;

pub struct Materials {
    options: MaterialOptions,
    job: Job,
}

enum Job {
    Pending(Receiver<Result<Maps>>, Instant),
    Installed,
    Failed(String),
    DeviceError(String),
}

impl Job {
    fn start(load: impl FnOnce() -> Result<Maps> + Send + 'static) -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        // 一次有限计算，不持有任何宿主资源。退出只丢弃接收端，不等待解码。
        let worker = thread::Builder::new()
            .name("exa-materials".into())
            .spawn(move || {
                let _ = tx.try_send(load());
            });
        Self::from_worker(worker.map(|_| rx))
    }

    fn from_worker(worker: std::io::Result<Receiver<Result<Maps>>>) -> Self {
        match worker {
            Ok(rx) => Self::Pending(rx, Instant::now()),
            Err(error) => Self::failed(anyhow::Error::new(error).context("无法启动地表材质线程")),
        }
    }

    fn failed(error: anyhow::Error) -> Self {
        let message = format!("照片地表不可用，保留程序材质。{error:#}");
        eprintln!("{message}");
        Self::Failed(message)
    }

    // 只有真正新建设备才调用。未消费的结果与设备无关，生成失败不重试。
    fn new_device(&mut self, start: impl FnOnce() -> Self) {
        if matches!(self, Self::Installed) {
            *self = start();
        }
    }
}

impl Materials {
    pub fn new(features: &Features) -> Self {
        Self {
            options: options(features),
            job: Job::start(Maps::load),
        }
    }

    pub fn new_device(&mut self) {
        self.job.new_device(|| Job::start(Maps::load));
    }

    /// 安装只在主线程执行。上传出错交给原图形错误路径，禁止再提交同一份数据。
    pub fn prepare(
        &mut self,
        flow: Flow,
        mode: Mode,
        install: impl FnOnce(&Maps, MaterialOptions) -> Result<()>,
    ) -> Result<bool> {
        if matches!(flow, Flow::Stopping | Flow::Exited) {
            return Ok(matches!(self.job, Job::Installed));
        }
        if let Job::Pending(rx, start) = &self.job {
            let result = match rx.try_recv() {
                Err(TryRecvError::Empty) => return Ok(false),
                Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("地表材质线程提前退出")),
                Ok(result) => result.context("生成地表材质失败"),
            };
            let waited = start.elapsed();
            self.job = match result {
                Ok(maps) => match install(&maps, self.options) {
                    Ok(()) => {
                        eprintln!("照片地表已安装，后台启动至取件 {waited:?}，尚需核对绘制");
                        Job::Installed
                    }
                    Err(error) => Job::DeviceError(format!("安装地表材质失败。{error:#}")),
                },
                Err(error) => Job::failed(error),
            };
        }
        match &self.job {
            Job::Failed(message) if flow == Flow::World && mode == Mode::Virtual => {
                bail!("{message}")
            }
            Job::DeviceError(message) => bail!("{message}"),
            Job::Installed => Ok(true),
            _ => Ok(false),
        }
    }
}

fn options(features: &Features) -> MaterialOptions {
    MaterialOptions {
        enabled: true,
        v4: features.v4,
        vegetation: features.vegetation,
        ..Default::default()
    }
}

/// 只取当前设备、同一次 encode_with_items 的不透明地形统计。
pub struct SurfaceFrame {
    ready: bool,
    photo: usize,
    solid: usize,
}

impl SurfaceFrame {
    pub fn new(ready: bool, draws: &Draws) -> Self {
        Self {
            ready,
            photo: draws.photo,
            solid: draws.solid,
        }
    }

    /// 仅检查地表要求。近区、帧数和超时仍由宿主判断。
    pub fn allow_shot(&self, flow: Flow, demo: bool) -> Result<bool> {
        if flow != Flow::World {
            return Ok(flow == Flow::Home);
        }
        if self.ready && self.photo > 0 && self.solid > 0 {
            return Ok(true);
        }
        if cfg!(feature = "window-check") && !demo {
            bail!("单人验收请求回读时缺少照片地表");
        }
        if self.ready && self.solid > 0 {
            bail!("地表已安装，但不透明地形未使用照片管线");
        }
        Ok(false)
    }

    pub fn log(&self, present: u64) {
        eprintln!(
            "第 {present} 帧地表就绪 {}，程序回退 {}，照片绘制 {}，不透明绘制 {}",
            self.ready,
            self.solid > self.photo,
            self.photo,
            self.solid
        );
    }
}
