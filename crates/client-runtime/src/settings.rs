//! Read startup intent and paths via [Startup::from_process]. Use [Startup::open_settings]
//! to load preferences with command-line overrides. Startup and resizing never write. After a menu change call
//! [SettingsFile::save]. Show failures and retain the current selection for retry.
//!
//! Describe preferences only. The host handles fullscreen, input, sound, GI readiness and captures.
//! Client session identity.rs still manages the identity path, UUID and first-start lock.
use std::io;

#[path = "settings/config.rs"]
mod config;
#[path = "settings/startup.rs"]
mod startup;
#[path = "settings/storage.rs"]
mod storage;

pub use startup::{Capture, Launch, Mode, Paths, Startup};
pub use storage::{save_feedback, SettingsFile};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UiScale {
    #[default]
    Auto = 0,
    Percent100 = 100,
    Percent110 = 110,
    Percent125 = 125,
}

impl UiScale {
    /// Return extra UI scaling relative to a 1280x800 canvas given the client area in pixels.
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

    /// Cascade count and first split fraction.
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
    pub bindings: crate::input::Bindings,
    pub motion: bool,
    pub survival_tutorial_complete: bool,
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
            bindings: Default::default(),
            motion: true,
            survival_tutorial_complete: false,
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

    /// Keep current quality on first selecting custom. Later selections restore the previous manual values.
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
        self.fov = finite(degrees, "field of view")?.clamp(55.0, 100.0).round();
        Ok(())
    }

    pub fn set_sensitivity(&mut self, value: f64) -> io::Result<()> {
        self.sensitivity =
            (finite(value, "mouse sensitivity")?.clamp(0.5, 2.0) * 20.0).round() / 20.0;
        Ok(())
    }

    pub fn set_world_volume(&mut self, percent: f64) -> io::Result<()> {
        self.world_volume = finite(percent, "world volume")?.clamp(0.0, 100.0).round();
        Ok(())
    }

    /// World sound only. UI sound has a separate toggle.
    pub fn world_gain(&self) -> f32 {
        if !self.world_muted {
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
        Err(invalid(format!("{field} must be finite")))
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
#[path = "settings/tests.rs"]
mod tests;
