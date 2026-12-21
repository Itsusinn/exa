use super::art::*;

fn drum(a: &mut Art, r: i32, h: i32) {
    let radius = r as f32;
    a.oval(0, h, radius, radius * 0.34, DARK);
    a.face(
        [[-r, -h], [r, -h], [r, h], [-r, h]],
        [STEEL, DARK, shade(DARK, -40), shade(STEEL, -10)],
    );
    a.rect(-r * 3 / 4, -h, r / 3, 2 * h, 0xd1d9d5);
    a.oval(0, -h, radius, radius * 0.34, PAPER);
}

pub(super) fn column(a: &mut Art, reflux: bool) {
    a.rect(-10, 12, 20, 4, DARK);
    a.rect(-14, -1, 12, 4, BRASS);
    for y in [-11, 9] {
        a.rect(3, y, 9, 3, STEEL);
    }
    if reflux {
        let tube = [[4, -12], [15, -12], [15, -2], [4, -2]];
        a.path(&tube, 4., ENAMEL);
        a.path(&tube, 1.5, GOOD);
    }
    drum(a, 6, 13);
    for y in [-7, 0, 7] {
        a.rect(-7, y, 14, 2, BRASS);
        a.rect(-6, y, 4, 1, PAPER);
    }
}

pub(super) fn tank(a: &mut Art) {
    a.rect(8, 5, 8, 4, STEEL);
    drum(a, 12, 11);
    a.oval(0, -11, 10., 3., DARK);
    a.rect(-4, -7, 6, 17, INK);
    a.rect(-3, 0, 4, 9, GOOD);
    for y in [-5, 0, 5] {
        a.rect(2, y, 3, 1, PAPER);
    }
}

pub(super) fn vessel(a: &mut Art) {
    a.oval(0, 8, 11., 7., DARK);
    drum(a, 11, 8);
    a.oval(0, -9, 11., 6., STEEL);
    a.oval(-2, -12, 6., 2., PAPER);
    a.rect(-12, 3, 24, 3, BRASS);
    a.dot(1, -4, 6., DARK);
    a.dot(1, -4, 4.5, PAPER);
    a.line([1, -3], [3, -7], 2., INK);
}

pub(super) fn exchanger(a: &mut Art) {
    a.rect(-12, -10, 24, 21, DARK);
    for x in (-11..12).step_by(4) {
        a.rect(x, -11, 2, 23, STEEL);
        a.rect(x, -11, 2, 3, PAPER);
    }
    for (s, tint) in [(-1, HOT), (1, COOL)] {
        a.rect(-16, 5 * s - 2, 32, 4, INK);
        a.line([-16, 5 * s], [16, 5 * s], 3., tint);
        a.poly([[13 * s, 5 * s], [5 * s, 0], [5 * s, 10 * s]], tint);
    }
}

// Horizontal pipes and exchanger shells share flanges and the right nozzle.
pub(super) fn pipe(a: &mut Art, y: i32, r: i32, flange: u32) {
    let h = y - r * 2 / 5;
    let b = y + r;
    a.rect(-15, y - r, 30, 2 * r, STEEL);
    a.face(
        [[-15, h], [15, h], [15, b], [-15, b]],
        [PAPER, STEEL, shade(DARK, -40), DARK],
    );
    let radius = r as f32;
    for x in [-12, 11] {
        a.oval(x, y, 2.4, radius + 2., flange);
        a.oval(x + 2, y, 2.4, radius + 2., shade(flange, -32));
        a.rect(x - 1, y - r - 2, 4, 2, shade(flange, 42));
    }
    a.oval(15, y, 2.4, radius, STEEL);
    a.oval(15, y, 1.6, radius - 1., INK);
}

pub(super) fn shell(a: &mut Art, hot: bool) {
    for x in [-9, 9] {
        a.rect(x - 2, 6, 4, 7, DARK);
        a.rect(x - 3, 12, 6, 2, STEEL);
    }
    if hot {
        a.rect(1, -15, 4, 11, STEEL);
        a.dot(3, -7, 6., BRASS);
    } else {
        for x in [-6, 6] {
            a.rect(x - 2, -12, 4, 12, COOL);
            a.rect(x - 3, -12, 6, 2, PAPER);
        }
    }
    pipe(a, 2, 6, if hot { HOT } else { COOL });
}

pub(super) fn rack(a: &mut Art) {
    for x in [-11, 11] {
        a.rect(x - 2, -4, 4, 18, DARK);
        a.rect(x - 2, -4, 2, 18, STEEL);
        a.rect(x - 5, 12, 10, 3, STEEL);
    }
    a.rect(-16, -3, 32, 5, BRASS);
    a.rect(-16, -3, 32, 2, PAPER);
    a.dot(0, -8, 7., STEEL);
    a.dot(0, -8, 4.5, INK);
}

pub(super) fn tee(a: &mut Art) {
    pipe(a, 5, 5, DARK);
    a.rect(-5, -11, 10, 17, ENAMEL);
    a.rect(-4, -11, 2, 16, GOOD);
    a.oval(0, -10, 8., 3., DARK);
    a.oval(0, -12, 8., 3., STEEL);
    a.oval(0, -12, 5., 2., INK);
}

pub(super) fn valve(a: &mut Art) {
    pipe(a, 5, 4, DARK);
    a.dot(0, 5, 7., BRASS);
    a.dot(-2, 3, 3., shade(BRASS, 45));
    a.rect(-2, -10, 4, 11, STEEL);
    a.oval(0, -10, 10., 5., 0xc04c38);
    a.oval(0, -11, 7., 2., INK);
    a.dot(0, -11, 2.5, PAPER);
}

pub(super) fn pump(a: &mut Art) {
    a.rect(-12, 9, 24, 5, DARK);
    a.rect(-12, 9, 24, 2, STEEL);
    pipe(a, 0, 4, DARK);
    a.dot(0, 0, 11., ENAMEL);
    a.oval(0, -2, 10., 9., GOOD);
    a.dot(0, 0, 8.5, shade(DARK, -40));
    a.poly([[-3, -5], [5, 0], [-3, 5]], BRASS);
}

pub(super) fn generator(a: &mut Art) {
    a.rect(-11, -14, 7, 4, STEEL);
    a.rect(-12, -11, 21, 6, HOT);
    a.rect(-12, -11, 21, 2, shade(HOT, 45));
    a.rect(-16, -8, 32, 21, DARK);
    a.rect(-13, -7, 26, 17, 0xec762a);
    a.rect(-13, -7, 26, 2, shade(HOT, 36));
    a.rect(-11, -3, 13, 11, INK);
    for y in [-2, 1, 4] {
        a.rect(-10, y, 11, 2, STEEL);
    }
    a.rect(4, -3, 7, 11, shade(DARK, -35));
    a.dot(7, 0, 2.6, BRASS);
    a.dot(7, 0, 1.4, INK);
    a.rect(6, 5, 3, 2, 0xff6243);
    for x in [-16, 13] {
        a.rect(x, -10, 3, 2, STEEL);
    }
    a.rect(-17, 10, 34, 2, STEEL);
}

pub(super) fn cable(a: &mut Art) {
    let jacket = 0x394957;
    for s in [-1, 1] {
        let y = -10 * s;
        a.line([0, y], [12 * s, y], 5., jacket);
        a.line([3 * s, y - 1], [12 * s, y - 1], 1.4, STEEL);
        a.line([11 * s, y], [17 * s, y], 3., 0xef9258);
        a.line([11 * s, y - 1], [17 * s, y - 1], 1., 0xffce92);
    }
    a.oval(0, 0, 14., 13., STEEL);
    a.oval(0, 0, 13., 12., jacket);
    a.dot(0, 0, 10., shade(STEEL, -25));
    a.dot(0, 0, 8.5, jacket);
    a.dot(0, 0, 6., INK);
    for x in [-10, 10] {
        a.rect(x - 5, -2, 10, 4, HOT);
        a.rect(x - 5, -2, 10, 1, PAPER);
    }
}

pub(super) fn intake(a: &mut Art) {
    let blue = 0x277fc6;
    a.path(&[[-6, -9], [-6, -16], [6, -16], [6, -9]], 2., STEEL);
    a.rect(4, -7, 11, 6, STEEL);
    a.rect(13, -9, 3, 10, DARK);
    a.oval(15, -4, 1.6, 3., INK);
    a.rect(-10, -10, 19, 11, blue);
    a.oval(0, -10, 9.5, 2.5, COOL);
    a.rect(-7, -10, 3, 10, COOL);
    a.rect(-9, 0, 17, 15, INK);
    for x in [-8, -4, 0, 4] {
        a.rect(x, 0, 2, 14, STEEL);
    }
    for y in [0, 7, 13] {
        a.rect(-10, y, 19, 2, if y == 7 { COOL } else { blue });
    }
}

pub(super) fn purifier(a: &mut Art) {
    a.rect(-17, -12, 34, 5, BRASS);
    a.rect(-13, -13, 26, 7, PAPER);
    for x in [-7, 7] {
        a.oval(x, 13, 5., 2.5, STEEL);
        a.rect(x - 5, -6, 10, 19, STEEL);
        a.rect(x - 5, -6, 8, 19, PAPER);
        a.rect(x - 6, -7, 12, 4, 0x246eb7);
        a.rect(x - 5, 10, 10, 2, COOL);
        a.rect(x - 2, -1, 4, 8, if x < 0 { COOL } else { ENAMEL });
    }
    a.dot(0, -11, 5., DARK);
    a.dot(0, -11, 3.5, PAPER);
    a.line([-1, -10], [2, -13], 1.7, 0xbb3929);
}
