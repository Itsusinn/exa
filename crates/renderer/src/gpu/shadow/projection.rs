//! Radial splits keep the map footprint independent of camera rotation and lens jitter.
use crate::Bounds;
use exa_client_runtime::settings::Shadow;
use glam::{Mat4, Vec3, Vec4};

pub(super) fn splits(level: Shadow) -> [f32; 4] {
    let distance = f32::from(level.distance());
    let (count, first) = level.cascades();
    if count == 2 {
        [first * distance, distance, 0., 0.]
    } else {
        [first * distance, 0.25 * distance, 0.5 * distance, distance]
    }
}

pub(crate) struct Cascade {
    pub clip: Mat4,
    pub pitch: f32,
}

impl Cascade {
    pub fn new(eye: Vec3, sun: Vec3, radius: f32, resolution: u32) -> Self {
        let forward = sun.normalize();
        let up = if forward.y.abs() > 0.99 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let right = up.cross(forward).normalize();
        let vertical = forward.cross(right);
        // Leave room at the rim for two filter taps, normal bias and snapping.
        let pitch = 2. * radius / (resolution - 8) as f32;
        let width = pitch * resolution as f32 * 0.5;
        let axis = |v: Vec3| {
            let texels = eye.as_dvec3().dot(v.as_dvec3()) / f64::from(pitch);
            v.extend((texels - texels.round()) as f32 * pitch) / width
        };
        // Keep high and off-camera casters. Greater depth is closer to the light.
        let range = radius + 160.;
        let clip = Mat4::from_cols(
            axis(right),
            axis(vertical),
            (forward / (2. * range)).extend(0.5),
            Vec4::W,
        )
        .transpose();
        Self { clip, pitch }
    }

    pub fn overlaps(&self, eye: Vec3, bounds: Bounds) -> bool {
        let a = bounds.min - eye;
        let b = bounds.max - eye;
        let center = (a + b) * 0.5;
        let half = (b - a) * 0.5;
        (0..3).all(|i| {
            let row = self.clip.row(i);
            let c = row.dot(center.extend(1.));
            let r = row.truncate().abs().dot(half) + 0.0001;
            c - r <= 1. && c + r >= if i == 2 { 0. } else { -1. }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_and_first_split_follow_the_saved_preset() {
        assert_eq!(splits(Shadow::Low), [12., 48., 0., 0.]);
        assert_eq!(splits(Shadow::Medium), [18., 72., 0., 0.]);
        assert_eq!(splits(Shadow::High), [10., 25., 50., 100.]);
        assert_eq!(splits(Shadow::Ultra), [14.400001, 36., 72., 144.]);
    }

    #[test]
    fn guard_band_and_off_axis_casters_survive_snapping() {
        let eye = Vec3::new(400003., 25.2, -700032.);
        for light in [Vec3::Y, -Vec3::X, Vec3::new(0.5, 0.4, 0.2).normalize()] {
            let c = Cascade::new(eye, light, 48., 1024);
            for n in [
                Vec3::X,
                Vec3::Y,
                Vec3::Z,
                c.clip.row(0).truncate().normalize(),
            ] {
                let point = c.clip.project_point3(n * 48.);
                assert!(point.x.abs() < 0.995 && point.y.abs() < 0.995);
                assert!((0.0..1.).contains(&point.z));
            }
            let bounds = |p| Bounds {
                min: eye + p - Vec3::ONE,
                max: eye + p + Vec3::ONE,
            };
            assert!(c.overlaps(eye, bounds(light * 156.)));
            assert!(!c.overlaps(eye, bounds(light * 211.)));
            assert!(!c.overlaps(eye, bounds(c.clip.row(1).truncate().normalize() * 60.)));
            assert!(c.clip.project_point3(light).z > 0.5);
        }
    }

    #[test]
    fn sub_texel_movement_does_not_swim() {
        let a = Cascade::new(Vec3::ZERO, Vec3::Y, 10., 1024);
        let eye = Vec3::X * a.pitch * 0.45;
        let b = Cascade::new(eye, Vec3::Y, 10., 1024);
        let p = Vec3::new(2., 3., 4.);
        assert!(a
            .clip
            .project_point3(p)
            .abs_diff_eq(b.clip.project_point3(p - eye), 1e-6));
    }
}
