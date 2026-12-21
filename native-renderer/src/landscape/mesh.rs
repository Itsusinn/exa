//! Build triangle batches once in metres, independently of GPU layout and gameplay entities.
use glam::{vec3, Vec3};
use std::f32::consts::TAU;

// Position, normal, linear reflectance, material ID and maximum wind displacement in metres.
// Match river.wgsl material IDs. Snow 0, rock 1, turf 2, bark 3, foliage 4,
// steel 5, brass 6, masonry 7, water 8 and sky 9.
pub(super) type Vertex = [f32; 11];

#[derive(Clone, Copy)]
pub(super) struct Paint(Vec3, f32);

pub(super) fn paint(rgb: u32, kind: u8) -> Paint {
    let [_, r, g, b] = rgb.to_be_bytes();
    let linear = |v: u8| (v as f32 / 255.).powf(2.2);
    Paint(vec3(linear(r), linear(g), linear(b)), kind as f32)
}

impl Paint {
    pub fn tint(self, gain: f32) -> Self {
        Self(self.0 * gain, self.1)
    }
}

pub(super) fn radial(angle: f32) -> Vec3 {
    vec3(angle.cos(), 0., angle.sin())
}

#[derive(Default)]
pub(super) struct Mesh(pub Vec<Vertex>);

impl Mesh {
    fn point(&mut self, p: Vec3, n: Vec3, Paint(c, k): Paint, bend: f32) {
        self.0
            .push([p.x, p.y, p.z, n.x, n.y, n.z, c.x, c.y, c.z, k, bend]);
    }

    pub fn block(&mut self, center: Vec3, size: Vec3, color: Paint) {
        for (n, u, v) in [
            (Vec3::X, Vec3::Y, Vec3::Z),
            (Vec3::Y, Vec3::Z, Vec3::X),
            (Vec3::Z, Vec3::X, Vec3::Y),
        ] {
            for sign in [-1., 1.] {
                let face = center + n * size * (sign * 0.5);
                let a = (u * sign + v) * size * 0.5;
                let b = (v - u * sign) * size * 0.5;
                for d in [a, b, -a, a, -a, -b] {
                    self.point(face + d, n * sign, color, 0.);
                }
            }
        }
    }

    /// Capped frustum along an arbitrary axis with smooth walls and sharp cap edges.
    pub fn tube(&mut self, from: Vec3, to: Vec3, radii: [f32; 2], sides: u32, c: Paint) {
        let axis = (to - from).normalize();
        let u = axis.any_orthonormal_vector();
        let v = axis.cross(u);
        let [r, s] = radii;
        let slope = (r - s) / to.distance(from);
        let rim = |i: u32| {
            let a = TAU * (i % sides) as f32 / sides as f32;
            let d = u * a.cos() + v * a.sin();
            (from + d * r, to + d * s, (d + axis * slope).normalize())
        };
        for i in 0..sides {
            let (a, b, n) = rim(i);
            let (d, e, m) = rim(i + 1);
            for (p, normal) in [
                (a, n),
                (d, m),
                (e, m),
                (a, n),
                (e, m),
                (b, n),
                (from, -axis),
                (d, -axis),
                (a, -axis),
                (to, axis),
                (b, axis),
                (e, axis),
            ] {
                self.point(p, normal, c, 0.);
            }
        }
    }

    /// Share leaf roots and tips across the folded midrib to prevent tearing in wind.
    pub fn leaf(&mut self, root: Vec3, tip: Vec3, width: f32, c: Paint, bend: f32) {
        let side = (tip - root).cross(Vec3::Y).normalize() * width;
        let mid = root.lerp(tip, 0.43) - Vec3::Y * width * 0.36;
        for offset in [side, -side * 0.86] {
            let edge = mid + offset;
            let mut n = (edge - root).cross(tip - root).normalize();
            if n.y < 0. {
                n = -n;
            }
            self.point(root, n, c.tint(0.48), 0.);
            self.point(edge, n, c, bend * 0.43);
            self.point(tip, n, c.tint(1.35), bend);
        }
    }
}
