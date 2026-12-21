use super::art::*;

pub(super) fn unknown(a: &mut Art) {
    a.dot(0, 0, 15., STEEL);
    a.dot(0, 0, 13., INK);
    a.path(
        &[
            [-5, -4],
            [-3, -8],
            [3, -8],
            [5, -5],
            [4, -2],
            [0, 1],
            [0, 4],
        ],
        3.,
        PAPER,
    );
    a.dot(0, 8, 2., PAPER);
}

pub(super) fn water(a: &mut Art) {
    a.rect(-5, -16, 10, 7, ENAMEL);
    a.rect(-9, -10, 18, 25, shade(COOL, -25));
    a.rect(-9, -7, 15, 20, COOL);
    a.rect(-9, -3, 18, 10, PAPER);
    a.rect(-7, -8, 2, 19, 0xffffff);
}

pub(super) fn bandage(a: &mut Art) {
    a.rect(-14, -10, 28, 22, 0xc8baa1);
    a.rect(-14, -12, 28, 20, PAPER);
    a.rect(-4, -12, 8, 24, ENAMEL);
    for y in [-6, 0, 6] {
        a.line([5, y], [13, y], 1.5, 0xc8baa1);
    }
}

pub(super) fn ration(a: &mut Art) {
    a.rect(-14, -12, 28, 24, shade(BRASS, -36));
    a.rect(-14, -10, 25, 19, BRASS);
    a.rect(-6, -12, 12, 24, ENAMEL);
    for y in [-5, 0, 5] {
        a.line([-3, y + 1], [3, y - 1], 2., PAPER);
    }
}

pub(super) fn berries(a: &mut Art) {
    a.line([-9, -12], [2, -6], 6., 0x91c266);
    a.line([1, -5], [10, -15], 5., 0x588d47);
    for [x, y] in [[-8, 1], [7, 0], [0, 8]] {
        a.dot(x, y, 8., 0x902d45);
        a.dot(x - 1, y - 2, 6., 0xdb4d61);
        a.dot(x - 3, y - 4, 2., 0xffcfc1);
    }
}

pub(super) fn pack(a: &mut Art, field: bool) {
    let c = if field { 0x648b75 } else { 0xbb834b };
    a.path(&[[-8, -9], [-8, -14], [4, -14], [4, -9]], 3., DARK);
    a.rect(-9, -16, 14, 2, STEEL);
    a.poly([[-16, -7], [-11, -11], [16, -11], [11, -7]], shade(c, 34));
    a.poly([[11, -7], [16, -11], [16, 9], [11, 13]], shade(c, -44));
    a.rect(-16, -7, 27, 20, shade(c, -18));
    a.rect(-16, -7, 27, 9, c);
    a.rect(-16, 1, 27, 2, shade(c, -54));
    for x in [-13, 5] {
        a.line([x + 1, -7], [x + 6, -11], 3., DARK);
        a.rect(x, -7, 3, 20, INK);
        a.rect(x - 1, 0, 5, 4, BRASS);
        a.rect(x - 1, 0, 5, 1, PAPER);
    }
    a.rect(-8, 1, 11, 3, PAPER);
    if field {
        a.rect(-4, -3, 3, 11, PAPER);
    }
}

pub(super) fn cloth(a: &mut Art) {
    for y in [7, 2, -3] {
        a.rect(-13, y - 3, 26, 6, 0x405565);
        a.rect(-13, y - 3, 26, 4, 0x84a7ba);
        a.dot(if y == 2 { -13 } else { 13 }, y - 1, 2.5, 0xabcada);
    }
    a.poly([[-13, -6], [-6, -13], [15, -13], [13, -6]], 0xbdd6dd);
    a.path(&[[-2, -13], [-8, -6], [-8, -1]], 3., 0x588098);
    for x in [-5, -1, 3, 7, 11] {
        a.line([x, -4], [x + 2, -4], 1.5, PAPER);
    }
}

pub(super) fn scrap(a: &mut Art) {
    a.poly([[-15, 5], [6, -13], [16, -7], [1, 12]], 0xbd6745);
    a.path(&[[-14, 4], [-5, -10], [1, 1], [14, -6]], 8., DARK);
    a.path(&[[-15, 2], [-5, -12], [1, -1], [14, -8]], 6., STEEL);
    a.path(&[[-16, 1], [-5, -14], [1, -3], [13, -10]], 1.7, 0xedf5f2);
    a.dot(9, -5, 2.1, DARK);
}

pub(super) fn crowbar(a: &mut Art) {
    let hook = [
        [-14, 14],
        [-10, 12],
        [6, -11],
        [9, -14],
        [13, -13],
        [15, -9],
        [12, -5],
    ];
    for (w, c) in [(6., INK), (4., STEEL), (1.3, PAPER)] {
        a.path(&hook, w, c);
    }
    a.line([-9, 10], [7, -12], 5., 0xb14432);
    a.line([-10, 9], [6, -13], 1.6, 0xfa9984);
    a.line([-8, 9], [-2, 1], 6., DARK);
    for [x, y] in [[-7, 8], [-6, 6], [-4, 4], [-3, 2]] {
        a.line([x - 2, y - 1], [x + 2, y + 1], 1.4, INK);
    }
}

fn handle(a: &mut Art, x: i32, y: i32) {
    a.line([-12, 13], [x, y], 6., 0x835138);
    a.line([-13, 12], [x - 1, y - 1], 3., 0xdaa56a);
}

pub(super) fn hammer(a: &mut Art) {
    handle(a, 5, -8);
    a.poly(
        [
            [-7, -8],
            [0, -16],
            [5, -16],
            [16, -7],
            [16, -2],
            [10, 4],
            [5, 3],
        ],
        0x78818a,
    );
    a.poly([[-7, -8], [0, -16], [5, -16], [0, -7]], STEEL);
    a.poly([[6, 3], [16, -7], [16, -2], [10, 4]], 0x45505a);
    for x in [-1, 3] {
        a.line([x, -3], [x + 7, -12], 2.5, 0xf0c987);
    }
}

pub(super) fn knife(a: &mut Art) {
    handle(a, -2, 2);
    a.poly([[-5, 0], [1, -10], [15, -16], [9, -3], [1, 5]], STEEL);
    a.poly([[-3, 2], [4, -7], [15, -16], [9, -3], [1, 5]], 0x576675);
    a.path(&[[1, 5], [9, -3], [15, -16]], 2., 0xe1eded);
    for x in [-6, -3] {
        a.line([x - 2, -x - 5], [x + 4, -x], 2., 0xf0c987);
    }
}
