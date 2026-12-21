use super::art::*;

// Keep gaps between side rails so frames and cargo bins remain distinct at 28 pixels.
pub(super) fn frame(a: &mut Art) {
    for x in [-11, 0, 11] {
        a.line([x + 2, -10], [x - 2, 10], 4., TIMBER);
    }
    for s in [-1, 1] {
        let y = s * 10;
        a.rect(-15 - s * 2, y - 1, 30, 5, DARK);
        a.rect(-15 - s * 2, y - 2, 30, 3, STEEL);
        for x in [-11, 11] {
            a.dot(x - s * 2, y, 1.6, PAPER);
        }
    }
}

pub(super) fn axle(a: &mut Art) {
    a.rect(-12, -3, 24, 7, DARK);
    a.rect(-12, -3, 24, 3, STEEL);
    a.dot(0, 0, 5., BRASS);
    a.dot(0, 0, 2.5, DARK);
    for x in [-12, 12] {
        a.oval(x - 1, 0, 4., 12., STEEL);
        a.oval(x + 1, 0, 4., 12., shade(DARK, -35));
        a.oval(x + 1, 0, 2.8, 8., STEEL);
        a.oval(x + 2, 0, 2., 4., BRASS);
    }
}

pub(super) fn seat(a: &mut Art) {
    a.rect(-10, 11, 23, 4, STEEL);
    a.rect(-6, 6, 14, 6, DARK);
    a.line([-7, 7], [-12, -15], 5., STEEL);
    a.line([-4, 4], [-8, -10], 7., TIMBER);
    a.rect(-10, 2, 24, 7, shade(TIMBER, -28));
    a.rect(-7, 2, 21, 4, shade(TIMBER, 22));
    a.rect(-15, -16, 11, 5, BRASS);
    a.dot(-7, 6, 3., STEEL);
    a.dot(-7, 6, 1.5, DARK);
}

pub(super) fn engine(a: &mut Art) {
    a.rect(9, -15, 5, 19, STEEL);
    a.rect(8, -15, 7, 3, DARK);
    a.rect(-14, -9, 21, 16, DARK);
    for x in [-14, -7, 0] {
        a.rect(x, -12, 5, 9, STEEL);
        a.rect(x, -12, 5, 2, PAPER);
    }
    a.rect(-12, -2, 25, 14, 0x966041);
    a.rect(-14, -3, 28, 3, BRASS);
    for y in [3, 7] {
        a.rect(-10, y, 9, 2, STEEL);
    }
    a.dot(8, 7, 9., STEEL);
    a.dot(8, 7, 6.5, DARK);
    a.dot(8, 7, 3., BRASS);
}

pub(super) fn cargo_box(a: &mut Art) {
    a.poly(
        [[-16, -5], [-11, -14], [12, -14], [16, -5]],
        shade(TIMBER, 30),
    );
    a.poly([[-12, -5], [-9, -11], [10, -11], [12, -5]], 0x543b2b);
    a.rect(-16, -5, 32, 18, shade(TIMBER, -42));
    for y in [-5, 1, 7] {
        a.rect(-16, y, 32, 5, TIMBER);
    }
    for x in [-15, 11] {
        a.rect(x, -6, 4, 19, STEEL);
        a.rect(x + 1, -3, 2, 2, DARK);
    }
    a.line([-10, 10], [10, -3], 3., 0xebbd85);
}
