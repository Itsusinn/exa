use super::art::*;

#[derive(Clone, Copy)]
pub(super) enum Pattern {
    Plain,
    Turf(u32),
    Wood,
    Birch,
    Leaf,
    Needle,
    Plank,
    Chest,
    Gravel,
    Brick,
    Strata,
    Ice,
    Ore(u32),
}

pub(super) fn block(a: &mut Art, base: u32, pattern: Pattern) {
    use Pattern::*;
    let top = match pattern {
        Turf(c) => c,
        Wood | Birch => 0xe3ba7f,
        _ => shade(base, 26),
    };
    a.face(
        [[-16, -8], [0, -16], [16, -8], [0, 0]],
        [shade(top, 18), top, shade(top, -12), top],
    );
    match pattern {
        Wood | Birch => {
            for r in [6, 11] {
                let ring = [
                    [-r, -8],
                    [0, -8 - r / 2],
                    [r, -8],
                    [0, -8 + r / 2],
                    [-r, -8],
                ];
                a.path(&ring, 1.4, 0xa07246);
            }
        }
        Ore(c) => {
            for [x, y] in [[-6, -8], [1, -12], [4, -6]] {
                a.line([x - 2, y - 1], [x + 2, y + 1], 3., c);
            }
        }
        Plank | Chest => {
            for i in [-4, 4] {
                a.line(
                    [-8 + i, -12 - i / 2],
                    [8 + i, -4 - i / 2],
                    1.5,
                    shade(base, -20),
                );
            }
        }
        Turf(_) | Leaf | Needle | Gravel => {
            for i in 0..7 {
                let tint = shade(top, if i % 2 == 0 { -18 } else { 22 });
                a.rect(i * 7 % 17 - 8, i * 3 % 7 - 11, 3, 2, tint);
            }
        }
        _ => {}
    }
    for s in [-1, 1] {
        let c = if s < 0 { base } else { shade(base, -28) };
        a.face(
            [[0, 0], [16 * s, -8], [16 * s, 9], [0, 17]],
            [shade(c, 8), c, shade(c, -22), shade(c, -12)],
        );
        match pattern {
            Plank | Chest | Brick | Strata => {
                for y in [5, 11] {
                    a.line([0, y], [16 * s, y - 8], 1.5, shade(c, -44));
                }
                if matches!(pattern, Brick) {
                    for [x, y] in [[11, -5], [5, 3], [11, 6]] {
                        a.line([s * x, y], [s * x, y + 5], 1.5, shade(c, -40));
                    }
                } else if matches!(pattern, Chest) {
                    a.rect(13 * s - 1, -6, 3, 16, 0x465654);
                    a.line([0, 5], [16 * s, -3], 2., INK);
                    if s < 0 {
                        a.rect(-11, -3, 6, 9, INK);
                        a.rect(-10, -2, 4, 7, BRASS);
                        a.rect(-10, -2, 4, 2, PAPER);
                    }
                }
            }
            Ice => {
                for x in [4, 9] {
                    a.line([s * x, 10 - x], [s * (x + 4), 3 - x], 1.6, PAPER);
                }
            }
            Wood => {
                for x in [3, 8, 13] {
                    a.rect(s * x - 1, x % 4 - x / 2, 2, 12, shade(c, -33));
                }
            }
            _ => {
                for i in 0..6 {
                    let x = 3 + i % 3 * 5;
                    let y = 4 + i * 7 % 11 - x / 2;
                    let tint = shade(c, if i % 2 == 0 { -24 } else { 18 });
                    match pattern {
                        Ore(vein) if i % 2 == 0 => {
                            let p = [s * (x - 2), y + 1];
                            let q = [s * (x + 2), y - 1];
                            a.line(p, q, 5., shade(c, -50));
                            a.line(p, q, 3.5, vein);
                        }
                        Birch => a.rect(s * x - 2, y, 4, 2, 0x465654),
                        Needle => a.line([s * x, y + 1], [s * (x + 2), y - 2], 2.5, tint),
                        Leaf => a.line([s * (x - 2), y], [s * (x + 1), y + 1], 2.5, tint),
                        Gravel => a.dot(s * x, y, 1.9, tint),
                        _ => a.dot(s * x, y, 1., tint),
                    }
                }
                if let Turf(grass) = pattern {
                    a.line([0, 2], [16 * s, -6], 4., shade(grass, -12));
                }
            }
        }
    }
}

// Steps have half the platform depth. Both use gravel texture.
pub(super) fn road(a: &mut Art, depth: i32) {
    let c = 0x928b83;
    let x = -8 - depth;
    let y = -9 + depth / 2;
    let b = x + 16;
    let r = 8 + depth;
    let t = y - depth;
    a.poly([[x, y], [b, y + 8], [b, y + 17], [x, y + 9]], c);
    a.poly(
        [[b, y + 8], [r, t + 8], [r, t + 17], [b, y + 17]],
        shade(c, -34),
    );
    a.poly([[x, y], [-b, t], [r, t + 8], [b, y + 8]], shade(c, 32));
    for i in 0..5 {
        let d = if i % 2 == 0 { depth * 2 / 3 } else { depth / 3 };
        let tint = if i % 2 == 0 { shade(c, 65) } else { c };
        a.rect(x + 2 + i * 2 + d * 2, y + 1 + i - d, 3, 2, tint);
    }
}

pub(super) fn bed(a: &mut Art) {
    a.rect(-15, -8, 3, 20, TIMBER);
    a.rect(12, 3, 3, 9, TIMBER);
    a.rect(-12, 2, 24, 5, TIMBER);
    a.rect(-12, -4, 24, 6, 0x49899d);
    a.rect(-11, -8, 8, 4, 0xfffff0);
}

pub(super) fn table(a: &mut Art) {
    a.rect(-14, -9, 28, 5, TIMBER);
    for x in [-12, 8] {
        a.rect(x, -4, 4, 17, TIMBER);
    }
}

pub(super) fn chair(a: &mut Art) {
    a.rect(-10, -15, 20, 12, TIMBER);
    for x in [-10, 7] {
        a.rect(x, -3, 3, 17, TIMBER);
    }
    a.rect(-11, 0, 22, 4, TIMBER);
}

pub(super) fn cabinet(a: &mut Art) {
    a.rect(-14, -13, 28, 26, 0x684530);
    for x in [-12, 1] {
        a.rect(x, -11, 11, 22, TIMBER);
    }
    for x in [-5, 3] {
        a.rect(x, -2, 2, 5, PAPER);
    }
}

pub(super) fn shelf(a: &mut Art) {
    for x in [-14, 11] {
        a.rect(x, -14, 3, 28, STEEL);
    }
    for y in [-14, -6, 3, 11] {
        a.rect(-11, y, 22, 3, TIMBER);
    }
}

pub(super) fn medical(a: &mut Art) {
    a.rect(-11, -14, 22, 28, 0xfffff0);
    a.rect(-7, -2, 14, 4, 0x278575);
    a.rect(-2, -7, 4, 14, 0x278575);
}

pub(super) fn toolbox(a: &mut Art) {
    a.path(&[[-6, -4], [-6, -10], [6, -10], [6, -4]], 3., STEEL);
    a.rect(-15, -4, 30, 15, 0xb94824);
    a.rect(-15, -4, 30, 4, STEEL);
    a.rect(-3, 0, 6, 4, PAPER);
}
