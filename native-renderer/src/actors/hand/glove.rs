//! The grip is at the origin. Positive Z points back along the sleeve.
use super::{rotation, HEEL};
use crate::miniatures::geometry::Mesh;
use glam::{vec3 as v, Vec3};

const CANVAS: u32 = 0x486469;
const FOLD: u32 = 0x31484e;
const PIPING: u32 = 0x759091;
const LEATHER: u32 = 0x54382b;
const HIDE: u32 = 0x795540;
const SEAM: u32 = 0x342622;
const BRASS: u32 = 0xc49350;
const AMBER: u32 = 0xe5a441;
const SLEEVE: Vec3 = v(48., 36., -9.);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Glove {
    Relaxed,
    Grip,
    Support,
    Sleeve,
}

impl Glove {
    pub const ALL: [Self; 4] = [Self::Relaxed, Self::Grip, Self::Support, Self::Sleeve];

    pub fn mesh(self, detailed: bool) -> Mesh {
        let mut m = Mesh::default();
        let mut piece = |at: Vec3, size: Vec3, color: u32, angles: Vec3, flare: f32| {
            let [_, r, g, b] = color.to_be_bytes();
            let tint = v(r as f32, g as f32, b as f32) / 255.;
            let q = rotation(angles);
            let half = size * 0.5;
            let (x, y) = (half.x, half.y);
            let cut = x.min(y) * 0.36;
            let corners = [
                (x - cut, y),
                (-x + cut, y),
                (-x, y - cut),
                (-x, -y + cut),
                (-x + cut, -y),
                (x - cut, -y),
                (x, -y + cut),
                (x, y - cut),
            ]
            .map(|(u, w)| {
                [
                    at + q * v(u, w, -half.z),
                    at + q * v(u * flare, w * flare, half.z),
                ]
            });
            for i in 0..8 {
                let j = (i + 1) % 8;
                let [a, b] = corners[i];
                let [c, d] = corners[j];
                let n = (c - a).cross(d - a).normalize();
                m.quad([a, c, d, b], [n; 4], tint);
                if i > 0 && j > 0 {
                    m.facet(corners[0][0], c, a, tint);
                    m.facet(corners[0][1], b, d, tint);
                }
            }
        };
        if self == Self::Sleeve {
            piece(
                v(1.14, -1.59, 1.53),
                v(1.15, 1.12, 3.65),
                CANVAS,
                SLEEVE,
                1.26,
            );
        }
        let mut part = |p, s, c, a| piece(p, s, c, a, 1.);
        match self {
            Self::Sleeve => {
                part(v(0.91, -1.10, 1.94), v(0.09, 0.09, 2.87), PIPING, SLEEVE);
                let axis = rotation(SLEEVE) * Vec3::Z;
                for (distance, width, length, color) in [
                    (0.94, 1.19, 0.18, FOLD),
                    (0.82, 1.20, 0.085, AMBER),
                    (0.68, 1.16, 0.21, CANVAS),
                    (0.54, 1.12, 0.08, PIPING),
                    (0.41, 1.02, 0.22, SEAM),
                ] {
                    part(
                        HEEL + axis * distance,
                        v(width, width * 0.94, length),
                        color,
                        SLEEVE,
                    );
                }
                part(
                    v(0.07, 0.19, 0.82),
                    v(0.48, 0.16, 0.12),
                    LEATHER,
                    v(35., 24., -12.),
                );
                part(
                    v(-0.05, 0.23, 0.89),
                    v(0.12, 0.13, 0.06),
                    BRASS,
                    v(35., 24., -12.),
                );
                // Keep the palm seated inside the cuff through the full swing.
                part(v(0.28, -0.24, 0.44), v(0.86, 0.78, 0.50), LEATHER, SLEEVE);
                if detailed {
                    part(v(0.43, -0.23, 1.42), v(0.68, 0.12, 0.48), FOLD, SLEEVE);
                    part(v(0.40, -0.17, 1.45), v(0.42, 0.10, 0.32), BRASS, SLEEVE);
                }
            }
            Self::Support => {
                part(
                    v(0.12, -0.17, 0.06),
                    v(0.95, 0.42, 0.92),
                    LEATHER,
                    v(0., 7., 0.),
                );
                part(v(0.13, -0.19, 0.46), v(0.72, 0.32, 0.17), HIDE, Vec3::ZERO);
                for i in [0_f32, 1., 2., 3.] {
                    let x = -0.30 + 0.23 * i;
                    let tip = -0.69 + (i - 1.).abs() * 0.036;
                    part(
                        v(x, -0.10, -0.44),
                        v(0.217, 0.24, 0.54),
                        LEATHER,
                        v(9., 0., 0.),
                    );
                    part(v(x, 0.08, tip), v(0.21, 0.37, 0.23), HIDE, v(-12., 0., 0.));
                }
                part(
                    v(-0.37, 0.04, 0.38),
                    v(0.32, 0.52, 0.35),
                    LEATHER,
                    v(20., 0., 36.),
                );
                part(
                    v(-0.51, 0.27, 0.42),
                    v(0.28, 0.33, 0.32),
                    HIDE,
                    v(-16., 0., 17.),
                );
                if detailed {
                    part(
                        v(-0.51, 0.26, 0.59),
                        v(0.20, 0.16, 0.06),
                        BRASS,
                        v(-16., 0., 17.),
                    );
                }
            }
            Self::Relaxed | Self::Grip => {
                part(
                    v(0.28, 0., 0.03),
                    v(0.55, 1.01, 0.81),
                    LEATHER,
                    v(0., -9., -6.),
                );
                part(
                    v(0.26, 0.04, 0.39),
                    v(0.51, 0.76, 0.15),
                    HIDE,
                    v(-8., 15., -6.),
                );
                for i in [0_f32, 1., 2., 3.] {
                    let y = 0.36 - i * 0.235;
                    let reach = 0.02 * (i - 1.).abs();
                    let bend = if self == Self::Grip {
                        0.
                    } else {
                        0.12 + 0.025 * i
                    };
                    part(
                        v(0.11, y, -0.31),
                        v(0.59, 0.222, 0.32),
                        LEATHER,
                        v(0., -9., 0.),
                    );
                    part(
                        v(-0.20 - bend, y, -0.21 + reach),
                        v(0.31 + bend, 0.213, 0.31),
                        HIDE,
                        v(0., 34., 0.),
                    );
                    part(
                        v(-0.25 - bend, y, 0.035 - bend),
                        v(0.22, 0.20, 0.29),
                        LEATHER,
                        v(0., -12., 0.),
                    );
                }
                part(
                    v(0.01, 0.22, 0.30),
                    v(0.61, 0.34, 0.32),
                    LEATHER,
                    v(9., 0., -24.),
                );
                part(
                    v(-0.25, 0.32, 0.21),
                    v(0.29, 0.29, 0.35),
                    HIDE,
                    v(-15., 31., 0.),
                );
                if detailed {
                    part(
                        v(0.32, 0.015, 0.49),
                        v(0.45, 0.64, 0.11),
                        SEAM,
                        v(-8., 15., -6.),
                    );
                    for i in [0., 1., 2.] {
                        part(
                            v(0.32, 0.22 - i * 0.19, 0.56),
                            v(0.40, 0.14, 0.09),
                            HIDE,
                            v(-8., 15., -6.),
                        );
                    }
                    part(
                        v(-0.06, 0.24, 0.46),
                        v(0.29, 0.19, 0.06),
                        BRASS,
                        v(9., 0., -24.),
                    );
                }
            }
        }
        m
    }
}
