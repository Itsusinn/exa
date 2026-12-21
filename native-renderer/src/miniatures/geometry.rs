use super::{Bounds, Vertex};
pub(super) use glam::{vec3 as v, Mat3, Vec3};
use std::f32::consts::TAU;

pub(super) const fn rgb(hex: u32) -> Vec3 {
    let [_, r, g, b] = hex.to_be_bytes();
    v(r as f32 / 255., g as f32 / 255., b as f32 / 255.)
}

pub(super) const STEEL: Vec3 = rgb(0xaabcc2);
pub(super) const DARK: Vec3 = rgb(0x394951);
pub(super) const BRASS: Vec3 = rgb(0xd6a354);
pub(super) const RED: Vec3 = rgb(0xbb3929);
pub(super) const COOL: Vec3 = rgb(0x64bfdc);
pub(super) const HOT: Vec3 = rgb(0xf19944);
pub(super) const MARINE: Vec3 = rgb(0x337d79);
pub(super) const OAK: Vec3 = rgb(0xb47c4c);
pub(super) const WORN: Vec3 = rgb(0xe5b783);
pub(super) const IVORY: Vec3 = rgb(0xfffff0);
pub(super) const ZERO: Vec3 = Vec3::ZERO;
pub(super) const X: Mat3 = Mat3::from_cols(Vec3::NEG_Y, Vec3::X, Vec3::Z);
pub(super) const Y: Mat3 = Mat3::IDENTITY;
pub(super) const Z: Mat3 = Mat3::from_cols(Vec3::X, Vec3::Z, Vec3::NEG_Y);

#[derive(Default)]
pub(crate) struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u16>,
}

impl Mesh {
    pub fn bounds(&self) -> Bounds {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for p in &self.vertices {
            min = min.min(p.position.into());
            max = max.max(p.position.into());
        }
        Bounds { min, max }
    }

    fn point(&mut self, p: Vec3, n: Vec3, color: Vec3) {
        self.vertices.push(Vertex {
            position: p.into(),
            normal: n.into(),
            srgb: color.into(),
            uv: [0.; 2],
            pattern: 0,
        });
    }

    pub fn facet(&mut self, a: Vec3, b: Vec3, c: Vec3, tint: Vec3) {
        let n = (b - a).cross(c - a).normalize();
        for p in [a, b, c] {
            self.indices.push(self.vertices.len() as u16);
            self.point(p, n, tint);
        }
    }

    pub fn quad(&mut self, corners: [Vec3; 4], normals: [Vec3; 4], tint: Vec3) {
        let i = self.vertices.len() as u16;
        self.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
        for (p, n) in corners.into_iter().zip(normals) {
            self.point(p, n, tint);
        }
    }

    pub fn cube(&mut self, pos: Vec3, size: Vec3, color: Vec3) {
        self.rotated(pos, size, color, Y);
    }

    pub fn rotated(&mut self, pos: Vec3, size: Vec3, color: Vec3, axes: Mat3) {
        for normal in FACES {
            let (right, up) = basis(normal);
            let p = normal - right - up;
            let corners = [p, p + 2. * right, p + 2. * (right + up), p + 2. * up];
            self.quad(
                corners.map(|q| pos + axes * (q * size * 0.5)),
                [axes * normal; 4],
                color,
            );
        }
    }

    /// Ten-sided cylinder with smooth walls and hard caps. Stretch along local Y with equal transverse radii.
    pub fn tube(&mut self, pos: Vec3, diameter: f32, length: f32, color: Vec3, axes: Mat3) {
        self.cylinder::<10>(pos, diameter, length, color, axes);
    }

    pub fn cylinder<const SIDES: usize>(
        &mut self,
        pos: Vec3,
        diameter: f32,
        length: f32,
        color: Vec3,
        axes: Mat3,
    ) {
        let h = axes.y_axis * (0.5 * length);
        let rim = |i| {
            let (s, c) = (TAU * (i % SIDES) as f32 / SIDES as f32).sin_cos();
            axes * v(s, 0., c)
        };
        for i in 0..SIDES {
            let (a, b) = (rim(i), rim(i + 1));
            let p = pos + a * (diameter * 0.5);
            let q = pos + b * (diameter * 0.5);
            self.quad([p - h, q - h, q + h, p + h], [a, b, b, a], color);
            self.facet(pos + h, p + h, q + h, color);
            self.facet(pos - h, q - h, p - h, color);
        }
    }

    pub fn tilt(&mut self, angle: f32) {
        let turn = Mat3::from_rotation_x(angle);
        for v in &mut self.vertices {
            v.position = (turn * Vec3::from(v.position)).into();
            v.normal = (turn * Vec3::from(v.normal)).into();
        }
    }
}

pub(super) const FACES: [Vec3; 6] = [
    Vec3::Y,
    Vec3::NEG_Y,
    Vec3::X,
    Vec3::NEG_X,
    Vec3::NEG_Z,
    Vec3::Z,
];

pub(super) fn basis(normal: Vec3) -> (Vec3, Vec3) {
    let up = if normal.y == 0. { Vec3::Y } else { Vec3::Z };
    (up.cross(normal), up)
}
