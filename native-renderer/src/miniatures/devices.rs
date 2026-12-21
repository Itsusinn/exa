//! Carried representations omit world dimensions, connections and operating state.
use super::geometry::*;
use std::f32::consts::TAU;

pub(super) fn rack(m: &mut Mesh) {
    for x in [-10., 10.] {
        m.cube(v(x, 0., 0.), v(3., 17., 4.), STEEL);
        m.cube(v(x, -9., 0.), v(7., 2., 9.), DARK);
        m.cube(v(x * 0.4, 10., 0.), v(2., 5., 4.), DARK);
    }
    m.cube(v(0., 7., 0.), v(28., 3., 5.), BRASS);
}

pub(super) fn column(m: &mut Mesh, reflux: bool) {
    m.tube(ZERO, 10., 34., STEEL, Y);
    m.tube(v(0., -17., 0.), 14., 3., DARK, Y);
    for y in [-10., 0., 10.] {
        m.tube(v(0., y, 0.), 11., 1.6, BRASS, Y);
    }
    if reflux {
        m.tube(v(10., 10., 0.), 3., 16., MARINE, Y);
        for y in [3., 17.] {
            m.tube(v(6., y, 0.), 3., 10., MARINE, X);
        }
    }
}

pub(super) fn tank(m: &mut Mesh) {
    m.tube(ZERO, 20., 22., STEEL, Y);
    m.tube(v(0., 11., 0.), 22., 2., DARK, Y);
    m.cube(v(0., 0., 10.), v(4., 16., 2.), DARK);
    m.cube(v(0., -3., 11.), v(2., 9., 1.), MARINE);
    m.tube(v(12., -7., 0.), 4., 8., STEEL, X);
}

pub(super) fn vessel(m: &mut Mesh) {
    m.tube(ZERO, 20., 22., STEEL, Y);
    for side in [-1., 1.] {
        m.tube(v(0., side * 12., 0.), 16., 3., STEEL, Y);
        m.tube(v(0., side * 14., 0.), 10., 2., STEEL, Y);
    }
    m.tube(ZERO, 21., 2., BRASS, Y);
    m.tube(v(0., 5., 10.), 6., 3., DARK, Z);
    m.tube(v(0., 5., 12.), 4., 1.2, IVORY, Z);
}

pub(super) fn exchanger(m: &mut Mesh) {
    m.cube(ZERO, v(19., 14., 10.), DARK);
    for x in [-9., -6., -3., 0., 3., 6., 9.] {
        m.cube(v(x, 0., 0.), v(2., 16., 12.), STEEL);
    }
    for y in [-4., 4.] {
        m.tube(v(0., y, 6.), 3., 30., if y < 0. { COOL } else { HOT }, X);
    }
}

pub(super) fn shell(m: &mut Mesh, hot: bool) {
    let tint = if hot { HOT } else { COOL };
    m.tube(ZERO, 13., 26., STEEL, X);
    m.tube(ZERO, 5., 34., DARK, X);
    for x in [-9., 9.] {
        m.tube(v(x, 0., 0.), 15., 2., tint, X);
        m.cube(v(x, -8., 0.), v(3., 6., 10.), DARK);
    }
    if hot {
        m.tube(v(3., 7., 0.), 9., 8., BRASS, Y);
        m.tube(v(3., 12., 0.), 4., 4., STEEL, Y);
    } else {
        for x in [-6., 6.] {
            m.tube(v(x, 7., 0.), 3., 6., COOL, Y);
        }
    }
}

pub(super) fn pipe(m: &mut Mesh) {
    m.tube(ZERO, 7., 28., STEEL, X);
    for x in [-12., 12.] {
        m.tube(v(x, 0., 0.), 11., 2., DARK, X);
    }
}

pub(super) fn tee(m: &mut Mesh) {
    pipe(m);
    m.tube(v(0., 7., 0.), 7., 14., MARINE, Y);
    m.tube(v(0., 13., 0.), 11., 2., DARK, Y);
}

pub(super) fn valve(m: &mut Mesh) {
    pipe(m);
    m.tube(ZERO, 12., 9., BRASS, X);
    m.tube(v(0., 8., 0.), 3., 10., STEEL, Y);
    m.tube(v(0., 13., 0.), 16., 2., RED, Y);
    m.tube(v(0., 14., 0.), 6., 2., DARK, Y);
}

pub(super) fn pump(m: &mut Mesh) {
    pipe(m);
    m.tube(ZERO, 18., 15., MARINE, Z);
    m.tube(v(0., 0., 8.), 12., 2., DARK, Z);
    m.tube(v(0., 0., 9.), 5., 2., BRASS, Z);
    m.cube(v(0., -9., 0.), v(22., 3., 18.), DARK);
}

pub(super) fn generator(m: &mut Mesh) {
    let orange = rgb(0xec762a);
    m.cube(v(0., -9., 0.), v(34., 3., 19.), DARK);
    m.cube(v(0., 0., 0.), v(28., 16., 15.), orange);
    m.cube(v(-3., 9., 0.), v(22., 4., 13.), HOT);
    m.tube(v(-9., 12., 0.), 6., 2., DARK, Y);
    for x in [-15., 15.] {
        for z in [-7., 7.] {
            m.cube(v(x, 0., z), v(2., 18., 2.), DARK);
        }
        m.cube(v(x, 10., 0.), v(2., 2., 16.), STEEL);
    }
    m.cube(v(-5., 0., 7.7), v(14., 12., 1.), rgb(0x202830));
    for y in [-4., -1., 2., 5.] {
        m.cube(v(-5., y, 8.5), v(12., 1., 1.), STEEL);
    }
    m.cube(v(8., 0., 7.7), v(9., 12., 1.), DARK);
    m.tube(v(8., 2., 8.5), 6., 1.5, BRASS, Z);
    m.tube(v(8., 2., 9.4), 3.4, 0.6, rgb(0x202830), Z);
    m.cube(v(8., -3., 8.5), v(4., 2., 1.), RED);
}

pub(super) fn cable(m: &mut Mesh) {
    let jacket = rgb(0x303944);
    // Stack 16-segment coils along Z with hexagonal cross sections and opposing exposed copper ends.
    for z in [-4., 0., 4.] {
        let point = |i: i32, j: i32| {
            let (s, c) = (TAU * (i % 16) as f32 / 16.).sin_cos();
            let (a, b) = (TAU * (j % 6) as f32 / 6.).sin_cos();
            let radial = v(c, s, 0.);
            let normal = radial * b + Vec3::Z * a;
            (radial * 9.5 + Vec3::Z * z + normal * 2.5, normal)
        };
        for i in 0..16 {
            for j in 0..6 {
                let ring = [
                    point(i, j),
                    point(i + 1, j),
                    point(i + 1, j + 1),
                    point(i, j + 1),
                ];
                m.quad(ring.map(|p| p.0), ring.map(|p| p.1), jacket);
            }
        }
    }
    for s in [-1., 1.] {
        m.cube(v(9.5 * s, 0., 0.), v(6., 3., 13.), HOT);
        m.tube(v(6. * s, 9.5 * s, 4. * s), 4.8, 12., jacket, X);
        m.tube(v(15. * s, 9.5 * s, 4. * s), 2.9, 6., rgb(0xef9258), X);
    }
}

pub(super) fn intake(m: &mut Mesh) {
    let blue = rgb(0x227dc5);
    m.tube(v(0., 5., 0.), 19., 10., blue, Y);
    m.tube(v(0., 11., 0.), 15., 3., COOL, Y);
    m.tube(v(9., 6., 0.), 7., 12., STEEL, X);
    m.tube(v(15., 6., 0.), 10., 2., DARK, X);
    m.tube(v(15.9, 6., 0.), 6., 1., rgb(0x172538), X);
    m.tube(v(0., -7., 0.), 14., 14., rgb(0x172538), Y);
    for i in 0..12 {
        let turn = Mat3::from_rotation_y(TAU * i as f32 / 12.);
        m.rotated(turn * v(0., -7., 7.6), v(1.5, 14., 1.6), STEEL, turn);
    }
    for y in [0., -7., -14.] {
        m.tube(v(0., y, 0.), 18., 2., if y != -7. { blue } else { COOL }, Y);
    }
    for x in [-5., 5.] {
        m.cube(v(x, 14., 0.), v(2., 5., 3.), DARK);
    }
    m.cube(v(0., 17., 0.), v(12., 2., 3.), DARK);
}

pub(super) fn purifier(m: &mut Mesh) {
    let blue = rgb(0x246eb7);
    let enamel = rgb(0xe9f2f2);
    m.cube(v(0., 10., 0.), v(26., 6., 10.), enamel);
    m.tube(v(0., 10., 0.), 4., 34., BRASS, X);
    for x in [-7., 7.] {
        m.tube(v(x, -3., 0.), 11., 20., enamel, Y);
        m.tube(v(x, 6., 0.), 13., 4., blue, Y);
        m.tube(v(x, -12., 0.), 11.5, 2., COOL, Y);
        m.tube(v(x, -14., 0.), 8., 2., STEEL, Y);
        m.cube(
            v(x, -3., 5.4),
            v(4., 9., 0.8),
            if x < 0. { COOL } else { MARINE },
        );
    }
    m.tube(v(0., 11., 5.), 7., 3., DARK, Z);
    m.tube(v(0., 11., 6.6), 5., 0.6, IVORY, Z);
    m.rotated(
        v(0.5, 11.5, 7.),
        v(0.75, 2.8, 0.5),
        RED,
        Mat3::from_rotation_z(-0.65),
    );
}
