//! Low-poly foliage from the R7 vegetation assets. All dimensions are local metres.
use super::Kind;
use glam::Vec3 as V;
use std::f32::consts::TAU;
use Kind::*;

const STEP: f32 = 2.3999631;
const UP: V = V::Y;
const ZERO: V = V::ZERO;
const ONE: V = V::ONE;
pub(super) type Vertex = [f32; 10];

#[derive(Default)]
pub(super) struct Mesh(pub Vec<Vertex>);

fn radial(angle: f32) -> V {
    V::new(angle.cos(), 0., angle.sin())
}

fn tint(hex: u32) -> V {
    V::new(
        (hex >> 16) as f32,
        ((hex >> 8) & 255) as f32,
        (hex & 255) as f32,
    )
    .map(|v| {
        let s = v / 255.;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    })
}

impl Mesh {
    fn face(&mut self, a: V, b: V, c: V, color: V, flex: V) {
        let [nx, ny, nz] = (c - a).cross(b - a).normalize().to_array();
        for (p, scale, weight) in [(a, 0.66, flex.x), (b, 1., flex.y), (c, 1.15, flex.z)] {
            let [r, g, b] = (color * scale).to_array();
            self.0.push([p.x, p.y, p.z, nx, ny, nz, r, g, b, weight]);
        }
    }

    fn leaf(&mut self, base: V, tip: V, width: f32, color: V, root: f32) {
        let side = (tip - base).cross(UP).normalize() * width;
        let mid = base.lerp(tip, 0.43) - UP * width * 0.36;
        let flex = V::new(root, root + (1. - root) * 0.43, 1.);
        self.face(base, mid + side, tip, color, flex);
        self.face(base, mid - side * 0.86, tip, color * 0.86, flex);
    }

    fn crown(&mut self, kind: Kind) {
        for i in 0..if kind == Broadleaf { 10 } else { 12 } {
            let d = radial(i as f32 * STEP);
            let tier = (i % 3) as f32 - 1.;
            let reach = 0.89 + 0.11 * (i as f32 * 4.1).sin();
            let (end, width, color) = match kind {
                Pine => {
                    let branch = radial((i / 3) as f32 * STEP);
                    let mut end = branch * (0.47 - tier.abs() * 0.15) * reach
                        + branch.cross(UP) * tier * 0.13;
                    end.y = if i < 9 {
                        -0.31 + tier.abs() * 0.15
                    } else {
                        0.21 - tier.abs() * 0.12
                    };
                    (end, 0.054, 0x42694b)
                }
                Birch => (
                    d * (0.36 - tier.abs() * 0.14) * reach + UP * (tier * 0.30 - 0.06),
                    0.087,
                    0x91ae46,
                ),
                _ => (
                    d * (0.44 - tier.abs() * 0.13) * reach
                        + UP * (tier * 0.28 + 0.018 * (i as f32).sin()),
                    0.145,
                    0x638e3d,
                ),
            };
            self.leaf(ZERO, end, width, tint(color) * reach, 0.);
        }
    }

    fn grass(&mut self) {
        for i in 0..8 {
            let d = radial(i as f32 * STEP);
            let side = d.cross(UP) * 0.021;
            let h = 0.35 - (i % 4) as f32 * 0.048;
            let base = d * 0.049 - UP * 0.015;
            let elbow = d * 0.09 + UP * h * 0.62;
            let tip = d * (0.46 - h) + UP * h;
            let green = tint(0x859746) * (1. - i as f32 * 0.04);
            let l = elbow - side * 0.62;
            let r = elbow + side * 0.62;
            self.face(base - side, base + side, r, green, V::new(0., 0., 0.35));
            self.face(base - side, l, r, green, V::new(0., 0.35, 0.35));
            self.face(l, r, tip, green * 1.3, V::new(0.35, 0.35, 1.));
        }
    }

    fn stem(&mut self, end: V, width: f32, color: V) {
        let base = -UP * 0.015;
        for side in [V::X * width, V::Z * width] {
            self.face(
                base - side,
                base + side,
                end + side,
                color,
                V::new(0., 0., 1.),
            );
            self.face(
                base - side,
                end - side,
                end + side,
                color,
                V::new(0., 1., 1.),
            );
        }
    }

    fn flower(&mut self) {
        let head = V::new(0.052, 0.42, 0.);
        let green = tint(0x597532);
        self.stem(head, 0.006, green);
        for i in 0..3 {
            let t = 0.16 + i as f32 * 0.18;
            let p = (-UP * 0.015).lerp(head, t);
            self.leaf(
                p,
                p + radial(i as f32 * STEP) * 0.14 + UP * 0.08,
                0.034,
                green,
                t,
            );
        }
        for i in 0..5 {
            let d = radial(i as f32 * TAU / 5.);
            self.face(
                head + UP * 0.018,
                head + d * 0.022,
                head + radial((i + 1) as f32 * TAU / 5.) * 0.022,
                V::new(0.96, 0.47, 0.04),
                ONE,
            );
            self.leaf(
                head + d * 0.012,
                head + d * 0.095 + UP * 0.035,
                0.036,
                V::new(0.82, 0.76, 0.57),
                1.,
            );
        }
    }

    fn shrub(&mut self) {
        let end = UP * 0.51;
        self.stem(end, 0.014, tint(0x65452c));
        for i in 0..16 {
            let t = 0.14 + i as f32 * 0.056;
            let base = (-UP * 0.015).lerp(end, t);
            let tip = base
                + radial(i as f32 * STEP) * (0.35 - t * t * 0.22)
                + UP * (0.10 + 0.02 * (i as f32).sin());
            self.leaf(base, tip, 0.093, tint(0x6a8c42) * (0.64 + t * 0.55), t);
        }
    }

    fn tuft(&mut self, rush: bool) {
        let (color, spread, height, width) = if rush {
            (tint(0x528544), 0.16, 0.70, 0.024)
        } else {
            (tint(0xbc883b), 0.22, 0.35, 0.018)
        };
        for i in 0..8 {
            let d = radial(i as f32 * STEP);
            let t = i as f32 / 7.;
            let tip = d * (0.04 + t * spread) + UP * height * (1. - t * 0.72);
            self.leaf(
                d * 0.05 - UP * 0.014,
                tip,
                width,
                color * (1.28 - t * 0.55),
                0.,
            );
            if rush && i < 2 {
                self.leaf(
                    tip - UP * 0.09,
                    tip + UP * 0.036 + d * 0.008,
                    0.022,
                    tint(0x81462a),
                    1.,
                );
            }
        }
    }

    fn pebble(&mut self) {
        for j in 0..3 {
            let center = radial(j as f32 * STEP) * (j as f32 * 0.10);
            let size = 1. - j as f32 * 0.29;
            let stone = tint(0x998e80) * (1. - j as f32 * 0.22);
            let top = center + V::new(0.038, 0.094, -0.011) * size;
            let point = |i: i32| {
                center - UP * 0.015
                    + radial(i as f32 * TAU / (5 - j) as f32) * V::new(0.17, 0., 0.12) * size
            };
            for i in 0..5 - j {
                self.face(point(i), point(i + 1), top, stone, ZERO);
            }
        }
    }

    fn frost_rock(&mut self) {
        let rock = tint(0x586475);
        let frost = tint(0xc6dcdf);
        let peak = V::new(-0.04, 0.165, 0.013);
        let point = |i: i32| radial(i as f32 * TAU / 5.) * V::new(0.23, 0., 0.15) - UP * 0.016;
        let rim = |p: V| p.lerp(peak, 0.60) + UP * p.x * 0.10;
        for i in 0..5 {
            let (a, b) = (point(i), point(i + 1));
            self.face(a, b, rim(a), rock, ZERO);
            self.face(b, rim(b), rim(a), rock, ZERO);
            self.face(rim(a), rim(b), peak, frost, ZERO);
        }
    }

    fn litter(&mut self) {
        for (i, hex) in [0xcc873b, 0x93673c, 0xad512b, 0xb3a046, 0x79502b]
            .into_iter()
            .enumerate()
        {
            let d = radial(i as f32 * STEP);
            let base = d * (0.028 + i as f32 * 0.028) - UP * 0.004;
            let tip = d * (0.29 - (i % 3) as f32 * 0.033) + UP * (0.05 - i as f32 * 0.008);
            let edge = base.lerp(tip, 0.45) + UP * 0.014;
            let side = d.cross(UP) * (0.062 - i as f32 * 0.004);
            self.face(base, edge + side, tip, tint(hex), ZERO);
            self.face(base, edge - side, tip, tint(hex) * 0.78, ZERO);
        }
    }

    pub fn append(&mut self, kind: Kind) -> std::ops::Range<u32> {
        let first = self.0.len() as u32;
        match kind {
            Broadleaf | Birch | Pine => self.crown(kind),
            Grass => self.grass(),
            Flower => self.flower(),
            Shrub => self.shrub(),
            Pebble => self.pebble(),
            Litter => self.litter(),
            Straw | Rush => self.tuft(kind == Rush),
            FrostRock => self.frost_rock(),
        }
        first..self.0.len() as u32
    }
}
