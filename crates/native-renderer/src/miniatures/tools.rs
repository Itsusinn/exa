//! Anchor tools at the grip. Separate flat normals preserve notches and ridges on stone blades and hammer heads.
use super::geometry::*;

pub(super) fn crowbar(m: &mut Mesh) {
    m.tube(v(0., 25., 0.), 5., 82., RED, Y);
    m.tube(ZERO, 5.7, 22., rgb(0x392c25), Y);
    for y in [-10., -6., -2., 2., 6., 10.] {
        m.tube(v(0., y, 0.), 6., 1., DARK, Y);
    }
    m.tube(v(0., 12., 0.), 5.4, 1.8, HOT, Y);
    m.cube(v(0., -19., 0.), v(5., 7., 4.), STEEL);
    m.rotated(
        v(0., -24., -1.),
        v(6., 5., 2.),
        STEEL,
        Mat3::from_rotation_x(0.35),
    );
    let path = [
        v(0., 65., 0.),
        v(0., 70., -3.),
        v(0., 71., -9.),
        v(0., 67., -14.),
    ];
    for (i, pair) in path.windows(2).enumerate() {
        let segment = pair[1] - pair[0];
        m.tube(
            (pair[1] + pair[0]) * 0.5,
            5.,
            segment.length() + 2.,
            if i < 2 { RED } else { STEEL },
            Mat3::from_rotation_x(segment.z.atan2(segment.y)),
        );
    }
    for x in [-1.8, 1.8] {
        m.rotated(
            v(x, 64., -15.),
            v(2.5, 8., 2.4),
            STEEL,
            Mat3::from_rotation_x(0.32),
        );
    }
}

pub(super) fn knife(m: &mut Mesh) {
    m.tube(v(0., 2., 0.), 4.6, 26., rgb(0x995831), Y);
    m.tube(v(0., -10., 0.), 4.9, 2., rgb(0x71442a), Y);
    let edge = [
        v(-2., 13., 0.),
        v(3., 14., 0.),
        v(5., 19., 0.),
        v(4., 24., 0.),
        v(4.4, 25., 0.),
        v(1., 34., 0.),
        v(-3., 27., 0.),
        v(-4., 19., 0.),
    ];
    for i in 0..edge.len() {
        let a = edge[i];
        let b = edge[(i + 1) % edge.len()];
        let tint = rgb(if matches!(i, 1 | 2 | 4) {
            0x9ba7b1
        } else {
            0x495361
        });
        m.facet(v(-1., 21., 2.2), a, b, tint);
        m.facet(v(-1., 21., -2.2), b, a, tint);
    }
    for i in [0., 1., 2.] {
        m.tube(
            v(0., 13. + i * 1.2, 0.),
            6. + i * 0.5,
            1.3,
            rgb(if i == 1. { 0xc89759 } else { 0x98663c }),
            Mat3::from_rotation_z(0.12),
        );
    }
}

pub(super) fn hammer(m: &mut Mesh) {
    m.tube(v(0., 12., 0.), 4.4, 46., rgb(0x97582e), Y);
    m.tube(v(0., -10., 0.), 5., 2.4, rgb(0x73442a), Y);
    let center = v(0., 30., 0.);
    let rim = [
        v(0., 5., -3.),
        v(0., 5., 3.),
        v(0., 2., 5.7),
        v(0., -3., 5.),
        v(0., -5.7, 2.),
        v(0., -5., -3.),
        v(0., -2., -5.6),
        v(0., 3., -5.),
    ];
    for side in [-1., 1.] {
        let end = center + Vec3::X * (12. * side);
        let outer = |i: usize| end + rim[i] * if i == 2 { 0.68 } else { 0.82 };
        let step = if side > 0. { 1 } else { rim.len() - 1 };
        for i in 0..rim.len() {
            let j = (i + step) % rim.len();
            m.facet(center + rim[i], center + rim[j], outer(i), rgb(0x515969));
            m.facet(
                outer(i),
                center + rim[j],
                outer(j),
                rgb(if i % 2 == 1 { 0x606977 } else { 0x434954 }),
            );
            m.facet(end, outer(i), outer(j), rgb(0x77818c));
        }
        m.tube(
            v(side * 2.8, 30., 0.),
            12.3,
            1.8,
            rgb(0xbd8a51),
            Mat3::from_rotation_z(side * 0.18) * X,
        );
    }
    for y in [21., 23., 25.] {
        m.tube(v(0., y, 0.), 5.3, 1.7, rgb(0xbd8e54), Y);
    }
}
