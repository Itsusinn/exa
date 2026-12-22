//! Retain original sun and moon paths, one shadow caster and nearby diffuse parameters.
use super::{smooth, Surface, Weather, START};
use crate::settings::Shadow;
use std::f64::consts::{FRAC_PI_6, TAU};

const DAY: f64 = 86400.0;

/// Directions point from observer to body. Match original hexadecimal sRGB colours with components in 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    pub solar: [f32; 3],
    pub toward_light: [f32; 3],
    pub moon: bool,
    pub color: [f32; 3],
    pub energy: f32,
    pub fog_color: [f32; 3],
    pub daylight: f32,
    pub dusk: f32,
    pub storm: f32,
    pub coverage: f32,
    pub drift: [f32; 2],
}

fn tint(from: [u8; 3], to: [u8; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| (from[i] as f32 * (1.0 - t) + to[i] as f32 * t) / 255.0)
}

impl Default for Sky {
    /// Use static morning light when V7 is off or the world is unavailable.
    fn default() -> Self {
        Self::at(START, [0.; 3])
    }
}

impl From<Weather> for Sky {
    /// Sample an isolated frame with the same two-second quantization as a fresh connection.
    fn from(weather: Weather) -> Self {
        Cycle::default().update(weather, 0.)
    }
}

impl Sky {
    fn at(seconds: f64, [cloud, precipitation, wind]: [f32; 3]) -> Self {
        let phase = TAU * (seconds - START) / DAY;
        let altitude = (2.0 * 38_f64.to_radians().tan() * (phase + FRAC_PI_6).sin()).atan();
        let (sin, cos) = (phase - 35_f64.to_radians()).sin_cos();
        let (y, radius) = altitude.sin_cos();
        let solar = [sin * radius, y, cos * radius].map(|v| v as f32);
        let moon = y < 0.;
        let daylight = smooth(-0.16, 0.32, y);
        let dusk = 1.0 - smooth(0., 0.30, y.abs());
        let storm = (cloud * cloud).max(precipitation);
        let color = if moon {
            [174., 202., 255.].map(|v| v / 255.)
        } else {
            tint([255, 153, 92], [255, 240, 218], smooth(0., 0.49, y))
        };
        let direct = if moon {
            0.16
        } else {
            1.02 * (1.0 + 0.10 * smooth(0.62, 0.84, y))
        };
        let fog = tint([69, 85, 117], [191, 203, 209], daylight);
        let warm = [208., 144., 118.];
        let wind = f64::from(wind) * 1.4;
        Self {
            solar,
            toward_light: if moon { solar.map(|v| -v) } else { solar },
            moon,
            color,
            energy: direct * smooth(0., 0.24, y.abs()) * (1.0 - 0.83 * storm),
            fog_color: std::array::from_fn(|i| fog[i] + (warm[i] / 255. - fog[i]) * dusk * 0.48),
            daylight,
            dusk,
            storm,
            coverage: cloud.max(precipitation),
            drift: [
                (phase.sin() * 18.0 + (phase * 9.0).sin() * wind) as f32,
                ((1.0 - phase.cos()) * 18.0 + (phase * 6.0).sin() * wind) as f32,
            ],
        }
    }
}

#[derive(Default)]
pub(super) struct Cycle {
    cached: Option<(i32, [f32; 3], Sky)>,
    cooldown: f32,
}

impl Cycle {
    pub(super) fn update(&mut self, w: Weather, dt: f32) -> Sky {
        let tick = (w.seconds.rem_euclid(DAY) / 2.0) as i32;
        let values = [w.cloud, w.rain.max(w.snow), w.wind];
        self.cooldown = (self.cooldown - dt).max(0.);
        if let Some((last, previous, sky)) = self.cached {
            let close = values
                .iter()
                .zip(previous)
                .all(|(a, b)| (a - b).abs() < 1e-5);
            if (self.cooldown > 0. && tick.abs_diff(last) <= 1) || (tick == last && close) {
                return sky;
            }
        }
        let sky = Sky::at(f64::from(tick) * 2.0, values);
        self.cached = Some((tick, values, sky));
        self.cooldown = 1.;
        sky
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Atmosphere {
    pub openness: f32,
    pub fill_scale: f32,
    /// Sky and ground diffuse fills have zero energy during direct-light fallback.
    pub bounce_energy: [f32; 2],
    pub bounce_color: [[f32; 3]; 2],
    pub fog_length: f32,
    pub fog_density: f32,
    pub water_openness: f32,
}

#[derive(Default)]
pub(super) struct LocalSky {
    previous: Option<[f32; 3]>,
    open: f32,
}

impl LocalSky {
    pub(super) fn update(
        &mut self,
        surface: &Surface,
        eye: [f32; 3],
        sky: Sky,
        gi: bool,
        shadow: Shadow,
        dt: f32,
    ) -> Atmosphere {
        let [x, y, z] = eye;
        let mut sum = 0.;
        for dz in (-4..=4).step_by(2) {
            for dx in (-4..=4).step_by(2) {
                if let Some(roof) = surface.height(x.floor() as i32 + dx, z.floor() as i32 + dz) {
                    sum += 1. - smooth(0., 9., f64::from(roof) - f64::from(y));
                }
            }
        }
        let target = sum / 25.;
        let nearby = self
            .previous
            .is_some_and(|p| eye.iter().zip(p).map(|(a, b)| (a - b).powi(2)).sum::<f32>() < 256.);
        self.previous = Some(eye);
        self.open = if nearby {
            self.open + (target - self.open) * (1. - (-6. * dt).exp())
        } else {
            target
        };
        let day = sky.daylight;
        let diffuse =
            0.055 + 0.05 * day + self.open * (0.035 + 0.075 * day) * (1. - 0.36 * sky.storm);
        let fog_length = match shadow {
            Shadow::High => 38.,
            Shadow::Ultra => 58.,
            _ => 0.,
        };
        Atmosphere {
            openness: self.open,
            fill_scale: 0.04 + 0.78 * self.open,
            bounce_energy: if gi {
                [diffuse, 0.11 + 0.045 * day]
            } else {
                [0.; 2]
            },
            bounce_color: [
                tint([150, 179, 238], [192, 214, 255], day),
                tint([178, 199, 238], [211, 219, 229], day),
            ],
            fog_length,
            fog_density: if fog_length > 0. {
                (0.00085 + 0.00065 * sky.storm) * self.open * (0.2 + 0.8 * day)
            } else {
                0.
            },
            water_openness: smooth(0.02, 0.55, f64::from(self.open)),
        }
    }
}
