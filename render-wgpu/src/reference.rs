//! Independent f64 pinhole projection. No GPU matrices, normals, or readback inputs.
use anyhow::{Context, Result};
use exa_render_scene::{Batch, Frame, Key, Manifest, Package};
use glam::{DVec2, DVec3};

pub struct View {
    pub eye: DVec3,
    right: DVec3,
    up: DVec3,
    forward: DVec3,
    focal: f64,
    pub width: usize,
    pub height: usize,
    near: f64,
    far: f64,
}

impl View {
    pub fn new(m: &Manifest, f: &Frame) -> Self {
        Self::at_size(m, f, m.viewport)
    }
    pub fn at_size(m: &Manifest, f: &Frame, size: [u32; 2]) -> Self {
        let (sy, cy) = f64::from(f.yaw).sin_cos();
        let (sp, cp) = f64::from(f.pitch).sin_cos();
        let right = DVec3::new(cy, 0., sy);
        let forward = DVec3::new(sy * cp, sp, -cy * cp);
        let [width, height] = size.map(|n| n as usize);
        Self {
            eye: DVec3::from(f.eye.map(f64::from)),
            right,
            forward,
            up: right.cross(forward),
            focal: height as f64 * 0.5 / (f64::from(f.fov_y_deg).to_radians() * 0.5).tan(),
            width,
            height,
            near: m.clip[0].into(),
            far: m.clip[1].into(),
        }
    }
    fn local(&self, p: DVec3) -> DVec3 {
        let v = p - self.eye;
        DVec3::new(v.dot(self.right), -v.dot(self.up), v.dot(self.forward))
    }
    fn project(&self, p: DVec3) -> DVec2 {
        p.truncate() * (self.focal / p.z) + DVec2::new(self.width as f64, self.height as f64) * 0.5
    }
    pub fn pixel(&self, world: DVec3) -> usize {
        let p = self.project(self.local(world));
        p.y.floor() as usize * self.width + p.x.floor() as usize
    }
    pub fn ray(&self, i: usize) -> DVec3 {
        let x = (i % self.width) as f64 + 0.5 - self.width as f64 * 0.5;
        let y = (i / self.width) as f64 + 0.5 - self.height as f64 * 0.5;
        self.forward + (self.right * x - self.up * y) / self.focal
    }
    pub fn distance(&self, d: f32) -> f64 {
        self.near * self.far / (self.near + f64::from(d) * (self.far - self.near))
    }
    // Does the ray reach the bottom of the world inside both the clip and the
    // guaranteed horizontal square? A clear here needs separate investigation.
    pub fn ground(&self, i: usize) -> Option<DVec3> {
        let r = self.ray(i);
        let t = -self.eye.y / r.y;
        let v = r * t;
        ((self.near..self.far).contains(&t) && v.x.abs().max(v.z.abs()) < self.far)
            .then_some(self.eye + v)
    }

    pub fn raster(&self, p: &Package, b: &Batch, fragments: &mut [usize]) -> Result<Vec<Pixel>> {
        let mut image = vec![Pixel::default(); self.width * self.height];
        for &id in &b.visible {
            let r = &p.manifest().resources[id];
            let offsets: &[[f32; 3]] = match &r.key {
                Key::Gallery { translations, .. } => translations,
                _ => &[[0.; 3]],
            };
            for &sid in &r.surfaces {
                let planes = p.planes(sid).context("missing CPU surface")?;
                let positions = planes.positions.as_chunks::<12>().0;
                for (row, &offset) in offsets.iter().enumerate() {
                    let tag = (id * 4 + 1 + row) as u32;
                    let points = positions
                        .iter()
                        .map(|v| {
                            let xyz = std::array::from_fn(|k| {
                                f64::from(f32::from_le_bytes(v.as_chunks::<4>().0[k]))
                                    + f64::from(offset[k])
                            });
                            self.local(DVec3::from_array(xyz))
                        })
                        .collect::<Vec<_>>();
                    for indices in planes.indices.as_chunks::<12>().0 {
                        let tri = std::array::from_fn(|k| {
                            points[u32::from_le_bytes(indices.as_chunks::<4>().0[k]) as usize]
                        });
                        self.clip(&mut image, tag, tri, &mut fragments[tag as usize]);
                    }
                }
            }
        }
        Ok(image)
    }

    fn clip(&self, image: &mut [Pixel], tag: u32, v: [DVec3; 3], count: &mut usize) {
        if v.iter().all(|p| p.z >= self.near) {
            self.triangle(image, tag, v, count);
        } else if v.iter().any(|p| p.z >= self.near) {
            let mut out = [DVec3::ZERO; 4];
            let mut n = 0;
            for k in 0..3 {
                let (a, b) = (v[k], v[(k + 1) % 3]);
                if a.z >= self.near {
                    out[n] = a;
                    n += 1;
                }
                if (a.z >= self.near) != (b.z >= self.near) {
                    out[n] = a.lerp(b, (self.near - a.z) / (b.z - a.z));
                    n += 1;
                }
            }
            for j in 2..n {
                self.triangle(image, tag, [out[0], out[j - 1], out[j]], count);
            }
        }
    }

    fn triangle(&self, image: &mut [Pixel], tag: u32, v: [DVec3; 3], count: &mut usize) {
        let [a, b, c] = v.map(|p| self.project(p));
        let area = (b - a).perp_dot(c - a);
        if area <= 0. {
            return;
        } // CW with downward screen Y
        let lo = a.min(b).min(c) - DVec2::splat(0.5 + EDGE);
        let hi = a.max(b).max(c) - DVec2::splat(0.5 - EDGE);
        if hi.x < 0. || hi.y < 0. {
            return;
        }
        let edges = [c - b, a - c, b - a];
        let margin = edges.map(|e| e.length() * EDGE);
        let inv = v.map(|p| p.z.recip() / area);
        let slope = (edges[0] * inv[0] + edges[1] * inv[1] + edges[2] * inv[2]).length();
        for y in (lo.y.ceil() as usize)..=(hi.y as usize).min(self.height - 1) {
            for x in (lo.x.ceil() as usize)..=(hi.x as usize).min(self.width - 1) {
                let p = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
                let e = [
                    edges[0].perp_dot(p - b),
                    edges[1].perp_dot(p - c),
                    edges[2].perp_dot(p - a),
                ];
                if (0..3).any(|k| e[k] < -margin[k]) {
                    continue;
                }
                let q = e[0] * inv[0] + e[1] * inv[1] + e[2] * inv[2];
                let t = q.recip();
                let pixel = &mut image[y * self.width + x];
                if (0..3).any(|k| e[k] <= margin[k]) || (t - self.far).abs() < 0.01 {
                    pixel.edge_q = pixel.edge_q.max(q + slope * EDGE);
                }
                if e.iter().any(|&w| w < 0.) || t > self.far || t < self.near {
                    continue;
                }
                *count += 1;
                pixel.add(Hit { tag, q, slope });
            }
        }
    }
}

// Subpixel quantization plus f32 world-camera cancellation near the eye.
// Keep the two closest *distinct* tags to reject ambiguous ties separately.
const EDGE: f64 = 0.125;
#[derive(Clone, Copy, Default, Debug)]
pub struct Hit {
    pub tag: u32,
    pub q: f64,
    slope: f64,
}
impl Hit {
    pub fn t(self) -> f64 {
        self.q.recip()
    }
    pub fn tolerance(self) -> f64 {
        let t = self.t();
        0.00025 + 0.00001 * t + 0.025 * self.slope * t * t
    }
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Pixel {
    pub front: Hit,
    pub back: Hit,
    edge_q: f64,
}
impl Pixel {
    fn add(&mut self, h: Hit) {
        if h.q >= self.front.q {
            if h.tag != self.front.tag {
                self.back = self.front;
            }
            self.front = h;
        } else if h.tag != self.front.tag && h.q > self.back.q {
            self.back = h;
        }
    }
    pub fn interior(self) -> bool {
        let f = self.front;
        if f.tag == 0 {
            return self.edge_q == 0.;
        }
        self.edge_q < f.q
            && f.tolerance() < 0.001 * f.t()
            && (self.back.tag == 0 || self.back.t() - f.t() > f.tolerance() + self.back.tolerance())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probes::matches_reference;
    #[test]
    fn reject_hidden_id_wrong_distance_and_ties() {
        let mut p = Pixel::default();
        let front = Hit {
            tag: 1,
            q: 0.5,
            slope: 0.,
        };
        let back = Hit {
            tag: 5,
            q: 0.25,
            slope: 0.,
        };
        p.add(back);
        p.add(front);
        p.add(back);
        assert!(p.interior());
        assert_eq!(p.back.tag, 5);
        assert!(matches_reference(p, 1, 2.00001));
        assert!(!matches_reference(p, 1, 2.01));
        assert!(!matches_reference(p, 5, 4.));
        assert!(!matches_reference(p, 0, 0.));
        p.add(Hit { tag: 9, ..front });
        assert!(!p.interior());
    }

    #[test]
    fn clockwise_screen_triangle_and_reversed_clip() {
        let v = View {
            eye: DVec3::ZERO,
            right: DVec3::X,
            up: DVec3::Y,
            forward: DVec3::NEG_Z,
            focal: 8.,
            width: 8,
            height: 8,
            near: 1.,
            far: 8.,
        };
        let mut pixels = vec![Pixel::default(); 64];
        let [a, b, c] = [
            DVec3::new(-1., -1., 2.),
            DVec3::new(1., -1., 2.),
            DVec3::new(0., 1., 2.),
        ];
        let mut count = 0;
        v.clip(&mut pixels, 1, [a, c, b], &mut count);
        assert_eq!(count, 0);
        v.clip(&mut pixels, 5, [a, b, c], &mut count);
        assert!(count > 0 && matches_reference(pixels[36], 5, 2.));
        assert!(pixels[36].interior());
        assert_eq!(v.distance(1.), 1.);
        assert_eq!(v.distance(0.), 8.);
        v.clip(&mut pixels, 9, [a, b, DVec3::new(0., 1., 0.)], &mut count);
        assert_eq!(pixels[28].front.tag, 9);
        assert_eq!(pixels[36].front.tag, 5);
    }
}
