//! Camera-relative reprojection. Keep both history images in unjittered pixel coordinates.
use super::Publication;
use crate::Projection;
use glam::{Mat4, Vec3};

// Eight distinct strata in each dimension, centered over the cycle.
const OFFSETS: [[f32; 2]; 8] = [
    [-7., 1.],
    [1., -5.],
    [-3., 7.],
    [5., -1.],
    [-5., -3.],
    [3., 5.],
    [-1., -7.],
    [7., 3.],
];

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub publication: Publication,
    pub seconds: f64,
    pub fov: f32,
    pub eye: Vec3,
    pub clip: Mat4,
}

pub(in crate::gpu) struct Step {
    pub(super) current: Frame,
    pub(super) transform: Mat4,
    pub(super) count: usize,
}

impl Frame {
    fn follows(&self, prev: &Frame) -> bool {
        self.publication == prev.publication
            && self.fov == prev.fov
            && (0.0..=0.25).contains(&(self.seconds - prev.seconds))
            && self.eye.distance_squared(prev.eye) <= 4.
            && self.clip.row(3).truncate().dot(prev.clip.row(3).truncate()) >= 0.9
    }

    pub fn step(
        self,
        previous: Option<(Frame, usize)>,
        size: [u32; 2],
        p: &mut Projection,
    ) -> Step {
        let Some((prev, count)) = previous.filter(|(f, _)| self.follows(f)) else {
            return Step {
                current: self,
                transform: Mat4::IDENTITY,
                count: 0,
            };
        };
        let [x, y] = OFFSETS[count % OFFSETS.len()];
        let jitter = Vec3::new(x / (8. * size[0] as f32), y / (8. * size[1] as f32), 0.);
        p.jitter(jitter);
        let transform =
            prev.clip * Mat4::from_translation(self.eye - prev.eye) * self.clip.inverse();
        Step {
            current: self,
            transform,
            count: count.wrapping_add(1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_client_runtime::{controller::Camera, input::View, terrain::Network, Scope};

    fn pose(x: f32) -> Projection {
        Projection::new(
            Camera {
                eye: [x, 6., 1.],
                view: View {
                    yaw: 0.4,
                    pitch: -0.12,
                },
                fov_degrees: 72.,
            },
            [800, 500],
        )
        .unwrap()
    }

    #[test]
    fn reset_on_camera_cuts_source_changes_and_clock_discontinuities() {
        let p = pose(0.);
        let base = Frame {
            publication: Some((
                Scope::default(),
                Some(Network {
                    session: 4,
                    epoch: 1,
                }),
            )),
            eye: p.eye,
            fov: 72.,
            clip: p.clip_from_relative,
            seconds: 0.,
        };
        let mut next = Frame {
            seconds: 0.016,
            ..base
        };
        assert!(next.follows(&base));
        next.eye.x = 2.;
        assert!(next.follows(&base));
        for cut in [
            Frame {
                seconds: -0.01,
                ..next
            },
            Frame {
                seconds: 0.251,
                ..next
            },
            Frame {
                eye: Vec3::X * 2.001 + base.eye,
                ..next
            },
            Frame {
                clip: base.clip * Mat4::from_rotation_y(1.),
                ..next
            },
            Frame { fov: 73., ..next },
            Frame {
                publication: None,
                ..next
            },
            Frame {
                publication: Some((Scope::default(), base.publication.unwrap().1)),
                ..next
            },
            Frame {
                publication: Some((
                    base.publication.unwrap().0,
                    Some(Network {
                        session: 4,
                        epoch: 2,
                    }),
                )),
                ..next
            },
        ] {
            assert!(!cut.follows(&base));
        }
    }

    #[test]
    fn jitter_is_centered_and_reprojection_recovers_a_static_world_point() {
        let mut p = pose(100001.);
        let f = Frame {
            publication: None,
            eye: p.eye,
            fov: 72.,
            clip: p.clip_from_relative,
            seconds: 1.,
        };
        let prev = Frame {
            eye: pose(100000.).eye,
            seconds: 0.99,
            ..f
        };
        let world = Vec3::new(100005., 3., -16.);
        let center = f.clip.project_point3(world - f.eye);
        let past = prev.clip.project_point3(world - prev.eye);
        let mut sum = Vec3::ZERO;
        for i in 0..8 {
            p = pose(f.eye.x);
            let step = f.step(Some((prev, i)), [800, 500], &mut p);
            let shift = p.clip_from_relative.project_point3(world - f.eye) - center;
            assert!(shift.z == 0. && shift.x.abs() < 1. / 800. && shift.y.abs() < 1. / 500.);
            sum += shift;
            assert!(step
                .transform
                .project_point3(center)
                .abs_diff_eq(past, 1e-5));
        }
        assert!(sum.length() < 1e-5);
    }
}
