use super::geometry::*;

#[derive(Clone, Copy)]
pub(super) enum Pattern {
    Plain,
    Grass,
    Moss,
    Wood,
    Birch,
    Strata,
    Chest,
    Coarse,
    Ice,
    Ore(u32),
}

use Pattern::*;

fn texel(mut base: Vec3, pattern: Pattern, x: i32, y: i32, vertical: f32) -> Vec3 {
    let noise = (x * 37 + y * 13 + x * y * 7 + y * y * 3) % 23;
    match pattern {
        Wood | Birch if vertical != 0. => {
            let ring = (2 * x - 7).abs().max((2 * y - 7).abs());
            base = rgb(if ring % 4 == 1 { 0xe3ba7f } else { 0xb08352 });
        }
        Birch if noise < 4 => base = DARK,
        Wood if (x + i32::from(noise == 0)) % 3 == 1 => base *= 0.76,
        Grass | Moss if vertical > 0. || (vertical == 0. && y >= 6 + x % 2) => {
            base = rgb(if matches!(pattern, Grass) {
                0x8ab95a
            } else {
                0x809555
            });
        }
        Ore(vein) if noise < 4 || (x == 3 && matches!(y, 2 | 3)) => base = rgb(vein),
        Chest if matches!(x, 3 | 4) && matches!(y, 4 | 5) => base = BRASS,
        Chest if matches!(x, 1 | 6) || y == 5 => base = DARK,
        Strata | Chest if matches!(y, 2 | 5) => base *= 0.68,
        Ice if matches!(x - y, -3 | 2) => base = rgb(0xdbf7ff),
        _ => {}
    }
    let contrast = if matches!(pattern, Coarse) {
        0.36
    } else {
        0.16
    };
    let target = if noise > 11 { Vec3::ONE } else { ZERO };
    base.lerp(target, contrast * (noise - 11).abs() as f32 / 11.)
}

pub(super) fn block(m: &mut Mesh, hex: u32, pattern: Pattern) {
    tiled(m, rgb(hex), pattern, Vec3::ONE);
}

pub(super) fn road(m: &mut Mesh, depth: f32) {
    tiled(m, rgb(0x928b83), Coarse, v(1., 0.5, depth));
}

// Each face uses 8 by 8 colour patches. Keep grass edges up and growth rings on log ends.
fn tiled(m: &mut Mesh, base: Vec3, pattern: Pattern, size: Vec3) {
    for n in FACES {
        let (right, up) = basis(n);
        let (u, v) = (right * 0.125, up * 0.125);
        for y in 0..8 {
            for x in 0..8 {
                let p = n * 0.5 + u * (x - 4) as f32 + v * (y - 4) as f32;
                m.quad(
                    [p, p + u, p + u + v, p + v].map(|q| q * size),
                    [n; 4],
                    texel(base, pattern, x, y, n.y),
                );
            }
        }
    }
}

// Layer the front view of the item icon in slices nine icon units thick, offset toward the viewer.
type Panel = (i8, i8, i8, i8, Vec3);
const TIMBER: Vec3 = rgb(0xc18a56);
pub(super) const BED: &[Panel] = &[
    (-15, -8, 3, 20, TIMBER),
    (12, 3, 3, 9, TIMBER),
    (-12, 2, 24, 5, TIMBER),
    (-12, -4, 24, 6, rgb(0x49899d)),
    (-11, -8, 8, 4, IVORY),
];
pub(super) const TABLE: &[Panel] = &[
    (-14, -9, 28, 5, TIMBER),
    (-12, -4, 4, 17, TIMBER),
    (8, -4, 4, 17, TIMBER),
];
pub(super) const CHAIR: &[Panel] = &[
    (-10, -15, 20, 12, TIMBER),
    (-11, 0, 22, 4, TIMBER),
    (-10, -3, 3, 3, TIMBER),
    (7, -3, 3, 3, TIMBER),
    (-10, 4, 3, 10, TIMBER),
    (7, 4, 3, 10, TIMBER),
];
pub(super) const CABINET: &[Panel] = &[
    (-14, -13, 28, 26, rgb(0x684530)),
    (-12, -11, 11, 22, TIMBER),
    (1, -11, 11, 22, TIMBER),
    (-5, -2, 2, 5, IVORY),
    (3, -2, 2, 5, IVORY),
];
pub(super) const SHELF: &[Panel] = &[
    (-14, -14, 3, 28, rgb(0x92a5af)),
    (11, -14, 3, 28, rgb(0x92a5af)),
    (-11, -14, 22, 3, TIMBER),
    (-11, -6, 22, 3, TIMBER),
    (-11, 3, 22, 3, TIMBER),
    (-11, 11, 22, 3, TIMBER),
];
pub(super) const MEDICAL: &[Panel] = &[
    (-11, -14, 22, 28, IVORY),
    (-7, -2, 14, 4, rgb(0x278575)),
    (-2, -7, 4, 14, rgb(0x278575)),
];
pub(super) const TOOLBOX: &[Panel] = &[
    (-7, -11, 14, 3, rgb(0x92a5af)),
    (-7, -8, 3, 4, rgb(0x92a5af)),
    (4, -8, 3, 4, rgb(0x92a5af)),
    (-15, -4, 30, 15, rgb(0xb94824)),
    (-15, -4, 30, 4, rgb(0x92a5af)),
    (-3, 0, 6, 4, IVORY),
];

pub(super) fn furniture(m: &mut Mesh, panels: &[Panel]) {
    for (i, &(x, y, w, h, tint)) in panels.iter().enumerate() {
        let [x, y, w, h] = [x, y, w, h].map(f32::from);
        m.cube(
            v(x + w * 0.5, -y - h * 0.5, i as f32 * 0.2),
            v(w, h, 9.),
            tint,
        );
    }
}
