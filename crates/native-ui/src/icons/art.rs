//! Use R7's centred 36-unit canvas. Build untextured egui triangle meshes on first use only.
use egui::{pos2, vec2, Color32, Mesh};

pub(super) const STEEL: u32 = 0xa8babe;
pub(super) const DARK: u32 = 0x51666b;
pub(super) const BRASS: u32 = 0xdaaa62;
pub(super) const COOL: u32 = 0x73c3de;
pub(super) const HOT: u32 = 0xed9144;
pub(super) const ENAMEL: u32 = 0x468e81;
pub(super) const TIMBER: u32 = 0xc18a56;
pub(super) const PAPER: u32 = 0xf1f0e9;
pub(super) const INK: u32 = 0x141c1d;
pub(super) const GOOD: u32 = 0x8acbae;

fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

pub(super) fn shade(c: u32, percent: i32) -> u32 {
    let mix = |v: u8| {
        let v = i32::from(v);
        (v + if percent < 0 { v } else { 255 - v } * percent / 100) as u8
    };
    let [_, r, g, b] = c.to_be_bytes();
    u32::from_be_bytes([0, mix(r), mix(g), mix(b)])
}

#[derive(Default)]
pub(super) struct Art(pub Mesh);

impl Art {
    // Triangle fans accept convex polygons only and interpolate vertex colours.
    pub fn face<const N: usize>(&mut self, points: [[i32; 2]; N], colors: [u32; N]) {
        let start = self.0.vertices.len() as u32;
        for ([x, y], c) in points.into_iter().zip(colors) {
            self.0.colored_vertex(pos2(x as f32, y as f32), rgb(c));
        }
        for i in 2..N as u32 {
            self.0.add_triangle(start, start + i - 1, start + i);
        }
    }

    pub fn poly<const N: usize>(&mut self, points: [[i32; 2]; N], c: u32) {
        self.face(points, [c; N]);
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        self.face(
            [[x, y], [x + w, y], [x + w, y + h], [x, y + h]],
            [shade(c, 12), c, shade(c, -18), c],
        );
    }

    pub fn line(&mut self, [x, y]: [i32; 2], [u, v]: [i32; 2], width: f32, c: u32) {
        let start = self.0.vertices.len() as u32;
        let a = pos2(x as f32, y as f32);
        let b = pos2(u as f32, v as f32);
        let d = (b - a).normalized().rot90() * (width * 0.5);
        for point in [a - d, a + d, b + d, b - d] {
            self.0.colored_vertex(point, rgb(c));
        }
        self.0.add_triangle(start, start + 1, start + 2);
        self.0.add_triangle(start, start + 2, start + 3);
    }

    pub fn path(&mut self, points: &[[i32; 2]], width: f32, c: u32) {
        for pair in points.windows(2) {
            self.line(pair[0], pair[1], width, c);
        }
        for &[x, y] in &points[1..points.len() - 1] {
            self.dot(x, y, width * 0.5, c);
        }
    }

    pub fn dot(&mut self, x: i32, y: i32, r: f32, c: u32) {
        self.oval(x, y, r, r, c);
    }

    pub fn oval(&mut self, x: i32, y: i32, w: f32, h: f32, c: u32) {
        let start = self.0.vertices.len() as u32;
        let center = pos2(x as f32, y as f32);
        let n = if w.max(h) > 4. { 24 } else { 12 };
        for i in 0..n {
            let (sin, cos) = (std::f32::consts::TAU * i as f32 / n as f32).sin_cos();
            self.0
                .colored_vertex(center + vec2(w * cos, h * sin), rgb(c));
            if i >= 2 {
                self.0.add_triangle(start, start + i - 1, start + i);
            }
        }
    }
}
