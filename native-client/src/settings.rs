//! 原生窗口从 [Startup::from_process] 取得启动意图与路径，用 [Startup::open_settings]
//! 读取偏好并应用命令行覆盖。启动和调整窗口尺寸都不写盘。菜单确认改变后调用
//! [SettingsFile::save]，失败时向玩家显示错误，保留当前选择供重试。
//!
//! 这里只描述偏好。实际全屏、输入、声音、GI 就绪和拍摄由宿主处理。
//! 身份路径、UUID 与首启锁继续由客户端会话的 identity.rs 管理。
use std::io;

#[path = "settings/config.rs"]
mod config;
#[path = "settings/startup.rs"]
mod startup;
#[path = "settings/storage.rs"]
mod storage;

pub use startup::{Capture, Features, Launch, Mode, Paths, Startup};
pub use storage::SettingsFile;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UiScale {
    #[default]
    Auto = 0,
    Percent100 = 100,
    Percent110 = 110,
    Percent125 = 125,
}

impl UiScale {
    /// 传入客户区像素尺寸。返回相对 1280×800 画布的额外界面倍率。
    pub fn factor(self, width: u32, height: u32) -> f32 {
        match self {
            Self::Auto => (width as f32 / 1280.0)
                .min(height as f32 / 800.0)
                .clamp(0.8, 1.0)
                .recip(),
            fixed => fixed as u8 as f32 / 100.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Antialiasing {
    Off,
    Fxaa,
    Msaa2,
    Msaa4,
    Taa,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shadow {
    Low,
    Medium,
    High,
    Ultra,
}

impl Shadow {
    pub fn distance(self) -> u16 {
        [48, 72, 100, 144][self as usize]
    }

    /// 级联数量和第一级分割比例。
    pub fn cascades(self) -> (u8, f32) {
        match self {
            Self::Low | Self::Medium => (2, 0.25),
            Self::High | Self::Ultra => (4, 0.1),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Particles {
    Sparse,
    Medium,
    Full,
}

impl Particles {
    pub fn density(self) -> f32 {
        [0.25, 0.5, 1.0][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality {
    pub antialiasing: Antialiasing,
    pub gi: bool,
    pub shadow: Shadow,
    pub particles: Particles,
}

impl Quality {
    const HIGH: Self = Self {
        antialiasing: Antialiasing::Msaa4,
        gi: true,
        shadow: Shadow::High,
        particles: Particles::Full,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Low,
    Medium,
    High,
    Ultra,
    Custom,
}

impl Preset {
    fn values(self) -> Option<Quality> {
        Some(match self {
            Self::Low => Quality {
                antialiasing: Antialiasing::Fxaa,
                gi: false,
                shadow: Shadow::Low,
                particles: Particles::Sparse,
            },
            Self::Medium => Quality {
                antialiasing: Antialiasing::Msaa2,
                gi: true,
                shadow: Shadow::Medium,
                particles: Particles::Medium,
            },
            Self::High => Quality::HIGH,
            Self::Ultra => Quality {
                shadow: Shadow::Ultra,
                ..Quality::HIGH
            },
            Self::Custom => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub scale: UiScale,
    pub motion: bool,
    pub ui_sound: bool,
    pub world_muted: bool,
    pub fullscreen: bool,
    world_volume: f64,
    fov: f64,
    sensitivity: f64,
    preset: Preset,
    custom: Option<Quality>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scale: UiScale::Auto,
            motion: true,
            ui_sound: true,
            world_muted: false,
            fullscreen: false,
            world_volume: 70.0,
            fov: 72.0,
            sensitivity: 1.0,
            preset: Preset::High,
            custom: None,
        }
    }
}

impl Settings {
    pub fn preset(&self) -> Preset {
        self.preset
    }

    pub fn quality(&self) -> Quality {
        self.preset
            .values()
            .or(self.custom)
            .unwrap_or(Quality::HIGH)
    }

    /// 首次选自定义时沿用当前画质，以后恢复上次手动调整的值。
    pub fn select(&mut self, preset: Preset) {
        if preset == Preset::Custom && self.custom.is_none() {
            self.custom = Some(self.quality());
        }
        self.preset = preset;
    }

    pub fn customize(&mut self, quality: Quality) {
        self.custom = Some(quality);
        self.preset = Preset::Custom;
    }

    pub fn fov(&self) -> f64 {
        self.fov
    }
    pub fn sensitivity(&self) -> f64 {
        self.sensitivity
    }
    pub fn world_volume(&self) -> f64 {
        self.world_volume
    }

    pub fn set_fov(&mut self, degrees: f64) -> io::Result<()> {
        self.fov = finite(degrees, "视野")?.clamp(55.0, 100.0).round();
        Ok(())
    }

    pub fn set_sensitivity(&mut self, value: f64) -> io::Result<()> {
        self.sensitivity = (finite(value, "鼠标灵敏度")?.clamp(0.5, 2.0) * 20.0).round() / 20.0;
        Ok(())
    }

    pub fn set_world_volume(&mut self, percent: f64) -> io::Result<()> {
        self.world_volume = finite(percent, "世界音量")?.clamp(0.0, 100.0).round();
        Ok(())
    }

    /// 只用于世界声音。界面音效有独立开关。
    pub fn world_gain(&self, features: &Features) -> f32 {
        if features.v7 && !self.world_muted {
            self.world_volume as f32 / 100.0
        } else {
            0.0
        }
    }
}

fn finite(value: f64, field: &str) -> io::Result<f64> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(invalid(format!("{field}必须为有限数值")))
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
#[path = "settings/tests.rs"]
mod tests;
