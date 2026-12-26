use super::geometry::*;

pub(super) fn bandage(m: &mut Mesh) {
    m.cube(ZERO, v(30., 20., 14.), IVORY);
    m.cube(ZERO, v(9., 21., 15.), MARINE);
    for y in [-6., 0., 6.] {
        m.cube(v(10., y, 7.), v(9., 1., 1.), rgb(0xc8baa1));
    }
}

pub(super) fn ration(m: &mut Mesh) {
    m.cube(ZERO, v(30., 22., 12.), BRASS);
    m.cube(ZERO, v(12., 23., 13.), MARINE);
    for y in [-5., 0., 5.] {
        m.rotated(
            v(0., y, 6.7),
            v(7., 2., 1.),
            IVORY,
            Mat3::from_rotation_z(0.2),
        );
    }
}

pub(super) fn water(m: &mut Mesh) {
    m.tube(ZERO, 18., 25., COOL, Y);
    m.tube(ZERO, 18.5, 9., IVORY, Y);
    m.tube(v(0., 14., 0.), 14., 3., STEEL, Y);
    m.tube(v(0., 18., 0.), 10., 5., MARINE, Y);
}

pub(super) fn berries(m: &mut Mesh) {
    for center in [v(-6., 0., -4.), v(6., 0., -4.), v(0., -4., 5.)] {
        m.tube(center, 14., 10., rgb(0x922747), Y);
        m.tube(center + Vec3::Y * 6., 10., 3., rgb(0xde5362), Y);
    }
    for s in [-1., 1.] {
        m.rotated(
            v(5. * s, 10., 0.),
            v(15., 3., 7.),
            rgb(0x77a442),
            Mat3::from_rotation_z(s * 0.48),
        );
    }
}

pub(super) fn cloth(m: &mut Mesh) {
    // Three alternating folds, straps and seams.
    for i in 0..3 {
        let y = i as f32 * 4.;
        let tint = rgb(0x97b7c8) * (1. - 0.12 * (2 - i) as f32);
        m.cube(v(0., y, 0.), v(26., 3.8, 17.), tint);
        m.tube(v(if i == 1 { 13. } else { -13. }, y, 0.), 4., 17., tint, Z);
        m.cube(v(0., y - 1.4, 8.5), v(26., 0.75, 0.25), rgb(0x415c71));
    }
    m.cube(v(-7., 8., 0.), v(3., 4., 17.3), rgb(0x476b83));
    for x in (-4..13).step_by(3) {
        m.cube(v(x as f32, 8.5, 8.5), v(1.7, 0.6, 0.4), rgb(0xe4dbc0));
    }
}

pub(super) fn scrap(m: &mut Mesh) {
    let rust = rgb(0xbc623b);
    m.rotated(ZERO, v(26., 2., 14.), rust, Mat3::from_rotation_y(0.19));
    m.rotated(
        v(-9., 6., 0.),
        v(14., 2., 11.),
        STEEL,
        Mat3::from_rotation_z(0.83),
    );
    m.rotated(
        v(-1., 6., 0.),
        v(13., 2., 11.),
        rgb(0x697f89),
        Mat3::from_rotation_z(-1.04),
    );
    let tilt = Mat3::from_rotation_z(0.48);
    m.rotated(v(8., 4., 0.), v(16., 2., 11.), STEEL, tilt);
    m.rotated(v(8., 4., 5.5), v(16., 1., 0.3), rgb(0xe0e6dd), tilt);
    m.tube(v(12., 6.9, 1.), 4., 0.6, rust, tilt);
    m.tube(v(12., 7.3, 1.), 2.5, 1.2, DARK, tilt);
}

pub(super) fn pack(m: &mut Mesh, field: bool) {
    let fabric = rgb(if field { 0x638275 } else { 0xb78550 });
    m.cube(ZERO, v(30., 18., 14.), fabric * 0.79);
    m.cube(v(0., 6., 0.), v(31., 8., 15.), fabric);
    m.cube(v(0., 13., 0.), v(12., 2., 3.), DARK);
    for side in [-1., 1.] {
        m.cube(v(side * 5., 11., 0.), v(2., 4., 3.), DARK);
        m.cube(v(side * 10., 0., 0.), v(3., 21., 16.), rgb(0x48352a));
        m.cube(v(side * 10., 1., 8.), v(4., 4., 1.), BRASS);
    }
    m.cube(v(0., 0., 7.6), v(10., 3., 1.), IVORY);
    if field {
        m.cube(v(0., 0., 7.6), v(3., 10., 1.1), IVORY);
    }
}

pub(super) fn remains(m: &mut Mesh) {
    m.cube(v(0., 0.16, 0.), v(0.52, 0.30, 0.34), rgb(0x98623e));
    m.cube(v(0., 0.30, 0.), v(0.54, 0.09, 0.36), rgb(0xc48d59));
    m.cube(v(0., 0.37, 0.), v(0.16, 0.05, 0.06), rgb(0x443c31));
    for s in [-1., 1.] {
        m.cube(v(s * 0.16, 0.18, 0.), v(0.055, 0.35, 0.38), rgb(0x423c30));
        m.cube(v(s * 0.16, 0.23, 0.), v(0.075, 0.05, 0.4), rgb(0xd2bc83));
    }
}
