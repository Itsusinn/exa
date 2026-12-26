//! Shared linear lighting for terrain and independently batched world objects.
use crate::miniatures::linear_rgb;
use exa_client_runtime::weather::Sky;

#[derive(Clone, Copy)]
pub(super) struct Lighting {
    // Three vec4s shared by all camera layouts, followed by sky-only data.
    pub light: [f32; 12],
    pub sky: [f32; 12],
    // Wave time, specular daylight, local sky access (negative when disabled), reflection weight.
    pub water: [f32; 4],
    pub wind_seconds: f32,
}

impl Default for Lighting {
    fn default() -> Self {
        // Preserve the reference view for tools that never sample a world clock.
        Self {
            light: [
                0.72, 0.60, -0.35, 0., 1., 0.90, 0.75, 0., 0.54, 0.63, 0.76, 0.,
            ],
            sky: [0.; 12],
            water: [0., 1., -1., 1.],
            wind_seconds: 0.,
        }
    }
}

impl From<Sky> for Lighting {
    fn from(s: Sky) -> Self {
        let mut data = Self::default();
        let light = &mut data.light;
        light[..3].copy_from_slice(&s.toward_light);
        light[3] = 1.;
        light[4..7].copy_from_slice(&linear_rgb(s.color).map(|x| x * s.energy));
        // Unoccluded hemispherical irradiance, modulated by local probes when available.
        for (value, night) in light[8..11].iter_mut().zip([0.075, 0.105, 0.175]) {
            *value = (night + (*value - night) * s.daylight) * (1. - 0.32 * s.storm);
        }
        data.sky[..3].copy_from_slice(&s.solar);
        data.sky[3] = s.daylight;
        data.sky[4..6].copy_from_slice(&s.drift);
        data.sky[6] = s.coverage;
        data.sky[7] = s.storm;
        data.sky[8..11].copy_from_slice(&linear_rgb(s.fog_color));
        data.sky[11] = s.dusk;
        data
    }
}

#[cfg(test)]
mod tests;
