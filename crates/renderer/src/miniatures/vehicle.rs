//! Tilt frames and cargo bins before computing bounds so crossbars and openings remain visible in hand.
use super::geometry::*;

pub(super) fn frame(m: &mut Mesh) {
    for z in [-9., 9.] {
        m.cube(v(0., 0., z), v(34., 4., 3.), DARK);
        m.cube(v(0., 2., z), v(34., 1., 4.), STEEL);
        for x in [-12., 12.] {
            m.cube(v(x, 0., z), v(5., 5.5, 4.5), STEEL * 0.8);
            m.tube(v(x, 0., z), 2., 5., BRASS, Z);
        }
    }
    for x in [-12., 0., 12.] {
        m.cube(v(x, 0., 0.), v(4., 3., 16.), OAK);
        m.cube(v(x - 1.5, 1.5, 0.), v(1., 0.3, 13.), WORN);
    }
    m.tilt(0.62);
}

pub(super) fn axle(m: &mut Mesh) {
    m.tube(ZERO, 3., 29., STEEL, X);
    m.tube(ZERO, 8., 6., DARK, X);
    m.tube(ZERO, 8.5, 2., BRASS, X);
    for side in [-1., 1.] {
        m.tube(v(side * 12., 0., 0.), 16., 5., DARK, X);
        m.tube(v(side * 12., 0., 0.), 12., 5.6, STEEL, X);
        m.tube(v(side * 12., 0., 0.), 7., 6., OAK, X);
        m.tube(v(side * 12., 0., 0.), 4., 8., BRASS, X);
    }
}

pub(super) fn seat(m: &mut Mesh) {
    for x in [-7., 7.] {
        m.cube(v(x, -3., 0.), v(3., 2., 19.), STEEL);
        m.cube(v(x, -1., 0.), v(2., 3., 14.), DARK);
        m.rotated(
            v(x, 10., -10.),
            v(2., 23., 2.),
            STEEL,
            Mat3::from_rotation_x(-0.18),
        );
    }
    m.cube(v(0., 1., 0.), v(20., 4., 19.), OAK * 0.8);
    for x in [-6., 0., 6.] {
        m.cube(v(x, 3., 1.), v(5.6, 1.5, 18.), OAK);
        m.rotated(
            v(x, 10., -7.),
            v(5.6, 16., 4.),
            OAK,
            Mat3::from_rotation_x(-0.18),
        );
    }
    m.cube(v(0., 21., -11.), v(17., 5., 6.), WORN);
    m.tube(v(0., 2., -7.), 5., 21., STEEL, X);
    m.tube(v(0., 2., -7.), 2.5, 22., DARK, X);
}

pub(super) fn engine(m: &mut Mesh) {
    m.cube(v(0., -6., 0.), v(26., 12., 15.), rgb(0x966041));
    m.cube(v(0., 0., 0.), v(28., 3., 17.), BRASS);
    m.cube(v(-3., 4., 0.), v(21., 6., 14.), DARK);
    for x in [-10., -3., 4.] {
        m.cube(v(x, 8., 0.), v(5., 7., 12.), STEEL);
        m.cube(v(x, 12., 0.), v(6., 1.5, 13.), STEEL.lerp(Vec3::ONE, 0.25));
    }
    m.tube(v(11., 7., -3.), 4., 14., STEEL, Y);
    m.tube(v(11., 14., -3.), 5., 2., DARK, Y);
    for y in [-8., -4.] {
        m.tube(v(-7., y, 8.), 1.8, 10., STEEL, X);
    }
    m.tube(v(7., -6., 9.), 15., 4., STEEL, Z);
    m.tube(v(7., -6., 11.), 11., 1., DARK, Z);
    m.tube(v(7., -6., 12.), 5., 3., BRASS, Z);
}

pub(super) fn cargo_box(m: &mut Mesh) {
    m.cube(v(0., -8., 0.), v(32., 2., 20.), OAK * 0.65);
    for side in [-1., 1.] {
        for y in [-5., 0., 5.] {
            let wood = if y != 0. { OAK } else { OAK * 0.86 };
            m.cube(v(0., y, side * 9.), v(32., 4.6, 2.), wood);
            m.cube(v(side * 15., y, 0.), v(2., 4.6, 16.), wood);
        }
        m.cube(v(0., 7.5, side * 9.), v(32., 1., 2.2), WORN);
        m.rotated(
            v(0., 0., side * 10.5),
            v(24., 2.5, 1.5),
            WORN,
            Mat3::from_rotation_z(0.52),
        );
        for x in [-14., 14.] {
            m.cube(v(x, 0., side * 9.), v(3., 17., 4.), STEEL);
            m.tube(v(x, 5., side * 11.), 1.6, 1., DARK, Z);
        }
    }
    m.tilt(0.22);
}
