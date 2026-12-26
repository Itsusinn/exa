//! Match ridge, shoreline and vegetation scale in menu_landscape.gd. The seed controls decoration only.
use super::mesh::{paint, radial, Mesh};
use glam::{vec3, Vec3};
use std::f32::consts::TAU;

struct Scatter(u32);

impl Scatter {
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        lo + (hi - lo) * (self.0 >> 8) as f32 / 16777216.
    }

    fn pine(&mut self, mesh: &mut Mesh, base: Vec3, height: f32) {
        mesh.block(
            base + Vec3::Y * height * 0.43,
            vec3(0.42, height * 0.86, 0.42),
            paint(0x917058, 3),
        );
        let shade = self.range(0.76, 1.22);
        for i in 0..5 {
            let span = height * (0.43 - 0.068 * i as f32);
            let at = base + Vec3::Y * height * (0.35 + 0.14 * i as f32);
            let c = paint(if i < 3 { 0x27463a } else { 0x406248 }, 4).tint(shade);
            mesh.block(at, vec3(span, height * 0.18, span * 0.64), c);
            mesh.block(at, vec3(span * 0.64, height * 0.17, span), c);
            // Twig tips break up the block silhouette. Distant trees retain only crown volumes.
            if base.z > -10. {
                for j in 0..28 {
                    let d = radial(j as f32 * 2.399963 + i as f32);
                    let root = at + d * span * 0.32;
                    let tip = at + d * span * self.range(0.52, 0.72)
                        - Vec3::Y * height * self.range(0.03, 0.15);
                    mesh.leaf(
                        root,
                        tip,
                        span * 0.105,
                        c.tint(self.range(0.85, 1.7)),
                        0.038,
                    );
                }
            }
            if base.z > 0. {
                // Each nearby pine cluster grows from inside the crown with one main and two lateral branches.
                for j in 0..110 {
                    let d = radial(j as f32 * 2.399963);
                    let root = at + d * span * 0.39 + Vec3::Y * height * self.range(-0.08, 0.07);
                    let tint = c.tint(self.range(0.9, 2.1));
                    let reach = span * self.range(0.18, 0.33);
                    for k in -2..=2 {
                        let side = d.cross(Vec3::Y) * k as f32 * 0.19;
                        let tip = root + (d + side - Vec3::Y * self.range(0.19, 0.9)) * reach;
                        mesh.leaf(root, tip, reach * 0.095, tint, 0.034);
                    }
                }
            }
        }
    }

    fn tuft(&mut self, mesh: &mut Mesh, base: Vec3, scale: f32, index: u32) {
        let angle = self.range(0., TAU);
        let shrub = index.is_multiple_of(8);
        let c = if shrub { 0x61823b } else { 0xa2ae4f };
        let tint = paint(c, 4).tint(self.range(0.55, 1.25));
        for j in 0..if shrub { 18 } else { 10 } {
            let d = radial(angle + j as f32 * 2.399963);
            let y = self.range(0.14, 0.36) * if shrub { 1.7 } else { 1. };
            let tip = base + (d * self.range(0.06, 0.27) + Vec3::Y * y) * scale;
            let width = if shrub { 0.078 } else { 0.023 };
            mesh.leaf(
                base + d * 0.038 * scale,
                tip,
                width * scale,
                tint,
                0.05 * scale,
            );
        }
        if index.is_multiple_of(13) {
            let bud = base + Vec3::Y * scale * 0.46;
            // Keep stems and centres fixed while outer petals sway.
            mesh.block(
                base.lerp(bud, 0.5),
                vec3(0.013, 0.46 * scale, 0.013),
                paint(0x557233, 4),
            );
            mesh.block(bud, Vec3::splat(0.05 * scale), paint(0xffb431, 4));
            let color = if self.range(0., 1.) < 0.65 {
                0xfff4cc
            } else {
                0xff8237
            };
            for j in 0..6 {
                let tip =
                    bud + (radial(angle + j as f32 * TAU / 6.) + Vec3::Y * 0.44) * scale * 0.105;
                mesh.leaf(bud, tip, scale * 0.043, paint(color, 4), 0.011);
            }
        }
    }
}

pub(super) fn hills(mesh: &mut Mesh) {
    let mut rng = Scatter(1288);
    for layer in 0..3 {
        let depth = 25 + layer * 26;
        let l = layer as f32;
        for x in (-depth - 12..depth + 14).step_by(2) {
            let x = x as f32;
            let rise = (x * 0.061 + 1.4 * l).sin().abs() * (6. + l * 3.);
            let top = (3. + l * 5. + rise + 2. * (x * 0.18).cos() + rng.range(-1., 1.)).round();
            let z = -(depth as f32) + (4. * (x * 0.15).sin()).round();
            let at = vec3(x, top, z);
            let size = vec3(2., top + 2., 14.);
            mesh.block(
                at - Vec3::Y * size.y * 0.5,
                size,
                paint(0x455a53, 1).tint(rng.range(0.84, 1.)),
            );
            if top > 21. {
                mesh.block(at + Vec3::Y * 0.5, vec3(2., 1., 14.), paint(0xe8e4d7, 0));
            } else if layer == 0 {
                let h = rng.range(2.5, 5.);
                rng.pine(mesh, at + Vec3::Z * 5., h);
            }
        }
    }
}

pub(super) fn shores(mesh: &mut Mesh) {
    let mut rng = Scatter(1289);
    let rock = paint(0x797361, 1);
    let turf = paint(0xa5b163, 2);
    for x in -25..=25 {
        let f = x as f32;
        let edge = (1.6 * (0.32 * f).sin() + 0.20 * f - 1.).round();
        let bank = vec3(f, 0., edge - 10.);
        mesh.block(bank - Vec3::Y, vec3(1., 3., 20.), rock);
        mesh.block(
            bank + Vec3::Y * 0.75,
            vec3(1., 0.5, 20.),
            turf.tint(rng.range(0.82, 1.)),
        );
        if !(1..=11).contains(&x) {
            let at = vec3(f, 1., edge - rng.range(2., 9.));
            let h = rng.range(3., 7.);
            rng.pine(mesh, at, h);
        }
        if x % 2 == 0 {
            let h = rng.range(4., 9.);
            rng.pine(mesh, vec3(f, 1., -13.), h);
        }
    }
    for x in -9..=9 {
        let f = x as f32;
        let edge = (9. - f.abs() * 0.72).round();
        let bank = vec3(f, 0., edge + 3.);
        mesh.block(bank - Vec3::Y * 0.5, vec3(1., 4., 6.), rock);
        mesh.block(bank + Vec3::Y * 1.75, vec3(1., 0.5, 6.), turf);
        for i in 0..34 {
            let at = vec3(f + rng.range(-0.49, 0.49), 2., edge + rng.range(0., 3.));
            let scale = rng.range(0.75, 1.45);
            rng.tuft(mesh, at, scale, i);
        }
    }
    rng.pine(mesh, vec3(8.35, 2., 6.5), 8.5);
    rng.pine(mesh, vec3(-6.8, 2., 6.), 9.);
    for x in -14..=14 {
        let f = x as f32;
        let edge = (1.6 * (0.32 * f).sin() + 0.20 * f - 1.).round();
        for i in 0..12 {
            let at = vec3(f + rng.range(-0.48, 0.48), 1., edge - rng.range(0.04, 1.9));
            if at.x < 1. || at.z > 0. || at.x > 11. {
                let scale = rng.range(0.55, 1.1);
                rng.tuft(mesh, at, scale, i);
            }
        }
    }
}
