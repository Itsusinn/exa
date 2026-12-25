//! Match the subpixel footprint of the world depth resolve for planar readings.
use super::Plane;

/// Physical target dimensions, independent of UI scale.
#[derive(Clone, Copy)]
pub enum DepthSampling {
    Center,
    Msaa2([u32; 2]),
    Msaa4([u32; 2]),
    Temporal([u32; 2]),
}

impl DepthSampling {
    pub(super) fn bias(self, plane: &Plane) -> f32 {
        let [width, height] = match self {
            Self::Center => return 0.,
            Self::Msaa2(size) | Self::Msaa4(size) | Self::Temporal(size) => size,
        };
        // Project tangents without dividing by w. Their cross product gives
        // the normal of the plane in NDC, where reverse depth is affine.
        let [x, y, z, w] = plane.origin;
        let tangent = |[a, b, c, d]: [f32; 4]| [a * w - x * d, b * w - y * d, c * w - z * d];
        let [a, b, c] = tangent(plane.right);
        let [d, e, f] = tangent(plane.up);
        let det = a * e - b * d;
        let dx = ((b * f - c * e) / det).abs() * 2. / width as f32;
        let dy = ((c * d - a * f) / det).abs() * 2. / height as f32;
        if !dx.is_finite() || !dy.is_finite() {
            return 0.;
        }
        // Bound both orientations of the standard sample pattern. The
        // temporal sequence reaches 7/16 of a pixel along either axis.
        match self {
            Self::Center => 0.,
            Self::Msaa2(_) => (dx + dy) * 0.25,
            Self::Msaa4(_) => dx.max(dy) * 0.375 + dx.min(dy) * 0.125,
            Self::Temporal(_) => (dx + dy) * (7. / 16.),
        }
    }
}

pub(super) fn adjust(z: f32, w: f32, bias: f32) -> f32 {
    // With infinite reverse Z, w is distance along the camera axis. Limit
    // the correction to less than 10 mm even for nearly edge-on surfaces.
    if bias <= 0. || w <= z || z <= 0. {
        return z;
    }
    (z + (w * bias).min(z * 0.01 / (w + 0.01))).min(w)
}

#[cfg(test)]
mod tests {
    use super::{adjust, DepthSampling, Plane};
    use crate::world_text::Label;

    const SIZE: [u32; 2] = [1280, 800];

    #[test]
    fn station_readings_survive_nearest_sample_and_stay_behind_foreground() {
        // Wiring, front, east, shutdown and reopen poses from the same station.
        let poses: [[f32; 4]; 5] = [
            [30.513344, 34.506603, 3.1440215, -0.14140254],
            [30.49979, 31.706604, 3.1415675, -0.0940141],
            [34.46005, 33.482105, 3.6875563, -0.10217904],
            [30.527868, 34.492844, 3.308509, -0.1391193],
            [30.527868, 34.492844, 2.9845335, -0.1393407],
        ];
        let s = 0.48_f32 / 0.87;
        let c = (1. - s * s).sqrt();
        let f = 1. / 36_f32.to_radians().tan();
        for (index, [x, z, yaw, pitch]) in poses.into_iter().enumerate() {
            let (a, b) = yaw.sin_cos();
            let (p, q) = pitch.sin_cos();
            let m = [
                [b * f / 1.6, -a * p * f, 0., a * q],
                [0., q * f, 0., p],
                [a * f / 1.6, b * p * f, 0., -b * q],
                [0., 0., 0.05, 0.],
            ];
            for origin in [27., 32.] {
                let label = Label {
                    center: [
                        origin + 1. + 0.8815 * s - x,
                        49.61 - 49.582,
                        41. - 0.8815 * c - z,
                    ],
                    basis: [[-c, 0., -s], [0., 1., 0.], [s, 0., -c]],
                    color: [1.; 4],
                    height: 0.04,
                    max_width: 0.31,
                    text: "101.33 kPa",
                };
                let plane = Plane::visible(&label, &m, 14.).unwrap();
                let distance = c * label.center[2] - s * label.center[0];
                for (u, v) in [(-0.15, -0.153), (0., 0.), (0.15, 0.205)] {
                    let [cx, cy, near, w] = plane.at(u, v);
                    // Intersect rays through individual samples with the dark
                    // backing 1 mm behind the text, independently of the bias.
                    let depth = |dx: f32, dy: f32| {
                        let right = (cx / w * 1.6 + dx / 400.) / f;
                        let up = (cy / w - dy / 400.) / f;
                        let forward = q - up * p;
                        let ray_x = b * right + a * forward;
                        let ray_z = a * right - b * forward;
                        near * (c * ray_z - s * ray_x) / (distance + 0.001)
                    };
                    assert!(near / w > depth(0., 0.));
                    let patterns: [(DepthSampling, &[[f32; 2]]); 3] = [
                        (DepthSampling::Msaa2(SIZE), &[[0.25, 0.25], [-0.25, -0.25]]),
                        (
                            DepthSampling::Msaa4(SIZE),
                            &[
                                [-0.125, -0.375],
                                [0.375, -0.125],
                                [-0.375, 0.125],
                                [0.125, 0.375],
                            ],
                        ),
                        (
                            DepthSampling::Temporal(SIZE),
                            &[[0.4375, 0.1875], [-0.4375, 0.0625], [-0.1875, 0.4375]],
                        ),
                    ];
                    for (mode, offsets) in patterns {
                        let nearest = offsets
                            .iter()
                            .map(|&[dx, dy]| depth(dx, dy))
                            .fold(0., f32::max);
                        if matches!(mode, DepthSampling::Msaa4(_)) {
                            assert_eq!(near / w >= nearest, index == 2);
                        }
                        let biased = adjust(near, w, mode.bias(&plane)) / w;
                        assert!(biased >= nearest);
                        assert!(biased < near / (w - 0.01));
                    }
                }
            }
        }
    }

    #[test]
    fn no_bias_for_flat_or_single_sample_and_no_near_plane_crossing() {
        let mut plane = Plane {
            origin: [0., 0., 0.05, 1.],
            right: [1., 0., 0., 0.],
            up: [0., 1., 0., 0.],
        };
        assert_eq!(DepthSampling::Msaa4(SIZE).bias(&plane), 0.);
        plane.right[3] = 0.9;
        assert_eq!(DepthSampling::Center.bias(&plane), 0.);
        assert_eq!(DepthSampling::Msaa2([0, 0]).bias(&plane), 0.);
        assert_eq!(adjust(0.05, 0.04, 1.), 0.05);
        assert_eq!(adjust(0.05, 0.051, 1.), 0.051);
        assert!(adjust(0.05, 1., 1.) < 0.05 / 0.99);
    }
}
