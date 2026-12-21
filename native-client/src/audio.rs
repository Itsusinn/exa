//! 原生立体声混音。世界音量只影响环境与脚步，界面音单独开关。失焦时全部停声。
//!
//! 启动时用 [Mixer::load] 加载项目原有的 22 份合成 WAV（目前位于
//! `godot/audio`，沿用项目许可），无需导入文件。窗口在焦点或设置变化时调用
//! [Mixer::configure]，每帧先 [Mixer::present] 再发 [Mixer::cue]。
//! 主菜单、断线或尚未就绪传 None。游戏内菜单仍传世界，死亡页保留环境声。
//!
//! 混音器由一个线程独占。宿主可预混到有界队列交给设备端，失焦或切换会话时
//! 也要丢弃队列中旧 PCM。混音不访问窗口、设备或世界，不调节系统音量。
mod pcm;
mod spatial;
mod world;

use pcm::{Bank, Voice};
pub use spatial::{Actor, Spatial};
use std::{io, path::Path};
use world::Environment;

/// 宿主提供与画面相同的世界秒和本地环境采样，各强度范围 0 到 1。
#[derive(Clone, Copy, Default)]
pub struct Weather {
    pub seconds: f64,
    pub exposure: f32,
    pub wind: f32,
    pub water: f32,
    pub forest: f32,
    pub rain: f32,
    pub snow: f32,
}

/// 只传就绪的本地漫游或已连接世界。相机与脚下身体坐标分开。
#[derive(Clone, Copy, Default)]
pub struct World<'a> {
    pub generation: u64,
    pub life_generation: u32,
    pub player_id: u32,
    pub menu_visible: bool,
    pub dead: bool,
    pub body: [f32; 3],
    pub grounded: bool,
    pub flying: bool,
    /// 已知地面方块 ID，空串表示未知。
    pub floor_id: &'a str,
    pub weather: Weather,
    /// 无相机或实体快照时传 None。
    pub spatial: Option<Spatial<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Click,
    Item,
    Hit,
}

#[derive(Default)]
struct Interface {
    voice: Voice,
    next_ms: u64,
}

pub struct Mixer {
    bank: Bank,
    ratio: f64,
    environment: Environment,
    steps: spatial::Steps,
    ui: Interface,
    gain: f32,
    ui_enabled: bool,
    identity: Option<(u64, u32, u32)>,
    menu: bool,
    dead: bool,
}

impl Mixer {
    /// 在音频回调外调用。固定种子可重放相同的环境起点、脚步和鸟鸣变化。
    pub fn load(root: impl AsRef<Path>, sample_rate: u32, seed: u64) -> io::Result<Self> {
        if !(8_000..=384_000).contains(&sample_rate) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "输出频率须在 8000 至 384000 Hz 之间",
            ));
        }
        Ok(Self {
            bank: Bank::load(root.as_ref())?,
            ratio: pcm::RATE as f64 / sample_rate as f64,
            environment: Environment::new(seed),
            steps: spatial::Steps::default(),
            ui: Interface::default(),
            gain: 0.0,
            ui_enabled: false,
            identity: None,
            menu: true,
            dead: false,
        })
    }

    /// 传设置的 world_gain（世界静音或 EXA_V7=0 时为零）和 ui_sound。
    /// 未配置时保持静音。失焦时立即调用，无需等待下一帧。
    pub fn configure(&mut self, focused: bool, world_gain: f32, ui_sound: bool) {
        let gain = if focused { unit(world_gain) } else { 0.0 };
        if self.gain > 0.0 && gain == 0.0 {
            self.stop_world();
        }
        self.gain = gain;
        self.ui_enabled = focused && ui_sound;
        if !self.ui_enabled {
            self.ui = Interface::default();
        }
    }

    fn stop_world(&mut self) {
        self.environment.reset();
        self.steps = spatial::Steps::default();
    }

    /// 退出或更换宿主时清空所有尾音和步距，保留用户设置。
    pub fn reset(&mut self) {
        self.stop_world();
        self.identity = None;
        self.menu = true;
        self.dead = false;
        self.ui = Interface::default();
    }

    /// delta 为实际帧间秒数，长帧不补播脚步。实体只在本次调用内按页读取。
    pub fn present(&mut self, world: Option<World<'_>>, delta: f32) {
        let identity = world.map(|w| (w.generation, w.life_generation, w.player_id));
        if self.identity != identity {
            self.reset();
            self.identity = identity;
        }
        let Some(w) = world else {
            return;
        };
        if w.dead && !self.dead {
            self.ui = Interface::default();
        }
        self.dead = w.dead;
        self.menu = w.menu_visible;
        if self.gain == 0.0 {
            return;
        }
        let delta = if delta.is_finite() { delta } else { 0.0 };
        self.environment.present(&self.bank, &w, delta);
        self.steps
            .present(if w.dead { None } else { w.spatial }, delta);
    }

    /// UI 只传一次性事件（打开面板或按钮、选中或更新物品、受伤）及单调毫秒。
    /// 返回是否发声。受伤可打断物品或点击，其他提示须等 75 ms 且不能打断受伤。
    pub fn cue(&mut self, cue: Cue, now_ms: u64) -> bool {
        if !self.ui_enabled || (cue == Cue::Hit && (self.menu || self.dead)) {
            return false;
        }
        if now_ms < self.ui.next_ms
            && (cue != Cue::Hit || self.ui.voice.clip == pcm::UI + Cue::Hit as usize)
        {
            return false;
        }
        let index = pcm::UI + cue as usize;
        let duration = (self.bank.samples(index).len() as u64 * 1000).div_ceil(pcm::RATE as u64);
        self.ui.next_ms = now_ms.saturating_add(75.max(duration));
        self.ui.voice = Voice::start(index, 0.1, 1.0);
        true
    }

    /// 诊断用，返回当前跟踪的丧尸数和正在播放的空间脚步数，分别至多 16 和 3。
    pub fn spatial_counts(&self) -> (usize, usize) {
        self.steps.counts()
    }

    /// 覆盖调用方给定的整块左右声道 PCM，范围 [-1, 1]，最多 10 个声部。
    /// 工作量仅随请求的帧数线性增长，无锁、无文件读取、无堆分配。
    pub fn mix(&mut self, out: &mut [[f32; 2]]) {
        out.fill([0.0; 2]);
        self.environment.mix(&self.bank, self.ratio, self.gain, out);
        self.steps.mix(&self.bank, self.ratio, self.gain, out);
        self.ui.voice.mix(&self.bank, self.ratio, [1.0; 2], out);
        for frame in out {
            for sample in frame {
                *sample = sample.clamp(-1.0, 1.0);
            }
        }
    }
}

fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn finite(position: [f32; 3]) -> bool {
    position.iter().all(|v| v.is_finite())
}

fn travel(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[cfg(test)]
mod tests;
