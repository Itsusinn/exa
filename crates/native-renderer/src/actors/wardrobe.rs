//! R7 actor and resident wardrobe. Joint-local dimensions are in centimetres.
use super::Mesh;
use glam::Vec3;
const CANVAS: u32 = 0x507f83;
const SEAM: u32 = 0x35575e;
const LEATHER: u32 = 0x503526;
const EDGE: u32 = 0x79533a;
const BRASS: u32 = 0xc39b58;
const AMBER: u32 = 0xeea43e;
const SOLE: u32 = 0x292323;
const TROUSERS: u32 = 0x394953;
const RAG: u32 = 0x79594b;
const TORN: u32 = 0x513e35;
const MOSS: u32 = 0x657f49;
const SKIN: u32 = 0xc9926a;
const HOOD: u32 = 0x803932;
const LINING: u32 = 0x47282c;
const FLAX: u32 = 0xc7a477;
const STEEL: u32 = 0x354555;
const CREAM: u32 = 0xeee2bf;
const JADE: u32 = 0x248779;
const PINE: u32 = 0x164947;
const OCHRE: u32 = 0xd78a32;
const DENIM: u32 = 0x354451;
const RUSSET: u32 = 0x994a2b;
const GLASS: u32 = 0x659699;
const IRON: u32 = 0xacb6b5;
const CURL: u32 = 0x392627;
const CHESTNUT: u32 = 0x763d29;

pub(super) fn block(mesh: &mut Mesh, center: [f32; 3], size: [f32; 3], color: u32) {
    let [_, r, g, b] = color.to_be_bytes();
    mesh.cube(
        Vec3::from(center) * 0.01,
        Vec3::from(size) * 0.01,
        Vec3::new(r as f32, g as f32, b as f32) / 255.,
    );
}
pub(super) fn torso(mesh: &mut Mesh, enemy: bool) {
    block(
        mesh,
        [0., 34., 0.],
        [46., 68., 32.],
        if enemy { RAG } else { CANVAS },
    );
    block(
        mesh,
        [0., 66., 0.],
        [36., 6., 34.],
        if enemy { TORN } else { SEAM },
    );
    block(mesh, [0., 6., 0.], [47., 9., 34.], LEATHER);
    block(
        mesh,
        [0., 6., -18.],
        [10., 7., 3.],
        if enemy { EDGE } else { BRASS },
    );
    block(mesh, [0., 6., -20.], [6., 3., 1.], LEATHER);
    if enemy {
        block(mesh, [-4., 61., -17.], [16., 12., 4.], MOSS);
        block(mesh, [-2., 54., -17.], [9., 5., 3.], MOSS);
        for i in [0., 1., 2.] {
            block(
                mesh,
                [9. - 4. * i, 41. - 5. * i, -16.5],
                [15. - 2. * i, 4., 2.],
                TORN,
            );
            block(mesh, [-18. + 13. * i, 0., 0.], [8., 8. - 2. * i, 33.], TORN);
        }
        block(mesh, [-14., 39., 16.], [11., 17., 2.], TORN);
        block(mesh, [-12., 42., 17.], [8., 8., 2.], MOSS);
    } else {
        block(mesh, [0., 38., -16.], [2., 54., 2.], SEAM);
        for side in [-1., 1.] {
            block(mesh, [side * 15., 44., 0.], [5., 47., 35.], LEATHER);
            block(mesh, [side * 15., 52., -18.], [6., 4., 2.], BRASS);
            block(mesh, [side * 11., 35., -18.], [15., 14., 4.], SEAM);
            block(mesh, [side * 11., 40., -20.], [16., 5., 2.], CANVAS);
            block(mesh, [side * 11., 39., -21.], [2., 2., 1.], BRASS);
        }
        block(mesh, [12., 46., -18.], [12., 3., 2.], AMBER);
        block(mesh, [-14., 9., -18.], [14., 14., 8.], EDGE);
        block(mesh, [-14., 13., -22.], [15., 6., 2.], LEATHER);
        block(mesh, [0., 38., 19.], [35., 32., 7.], SEAM);
        block(mesh, [0., 48., 23.], [36., 10., 2.], CANVAS);
        block(mesh, [0., 47., 25.], [16., 3., 2.], AMBER);
    }
}

pub(super) fn head(mesh: &mut Mesh, enemy: bool) {
    let skin = if enemy { MOSS } else { SKIN };
    let shade = if enemy { 0x465934 } else { 0x995f44 };
    block(mesh, [0., 23., 0.], [44., 42., 44.], skin);
    block(mesh, [0., 6., -7.], [35., 12., 32.], skin);
    block(mesh, [0., 20., -23.], [5., 9., 5.], shade);
    for side in [-1., 1.] {
        block(mesh, [side * 22., 20., 0.], [4., 9., 7.], shade);
        block(mesh, [side * 11., 22., -22.], [10., 7., 2.], shade);
        block(mesh, [side * 10., 22., -23.], [7., 4., 2.], 0xdbd1af);
        block(mesh, [side * 9., 22., -24.], [4., 5., 1.], SOLE);
        block(mesh, [side * 10., 27., -23.], [13., 3., 3.], SOLE);
    }
    if enemy {
        block(mesh, [-3., 10., -23.], [21., 6., 2.], SOLE);
        block(mesh, [-6., 12., -24.], [7., 3., 2.], 0xa89e7b);
        block(mesh, [12., 16., -23.], [8., 3., 2.], shade);
        block(mesh, [0., 39., 6.], [45., 9., 33.], TORN);
        block(mesh, [-13., 42., -9.], [17., 9., 17.], SOLE);
        block(mesh, [-19., 33., -15.], [5., 10., 9.], SOLE);
    } else {
        block(mesh, [0., 9., -23.], [13., 2., 2.], LEATHER);
        block(mesh, [0., 26., 17.], [45., 25., 12.], LEATHER);
        block(mesh, [0., 40., 0.], [46., 14., 46.], SEAM);
        block(mesh, [0., 39., -23.], [40., 4., 12.], CANVAS);
        block(mesh, [0., 43., -24.], [9., 4., 2.], AMBER);
    }
}

pub(super) fn arm(mesh: &mut Mesh, enemy: bool, side: f32) {
    if enemy {
        block(mesh, [0., -30., 0.], [14., 60., 23.], MOSS);
        let length = if side < 0. { 26. } else { 39. };
        block(mesh, [0., length * -0.5, 0.], [16., length, 28.], RAG);
        block(mesh, [side * 5., -length, 0.], [5., 12., 26.], TORN);
        block(mesh, [0., -62., 0.], [15., 16., 23.], MOSS);
        block(mesh, [-side * 7., -60., -7.], [5., 10., 8.], 0x526939);
    } else {
        block(mesh, [0., -27., 0.], [16., 54., 27.], CANVAS);
        block(mesh, [0., -14., 0.], [17., 5., 28.], AMBER);
        block(mesh, [0., -31., 11.], [14., 16., 7.], SEAM);
        block(mesh, [0., -51., 0.], [17., 9., 28.], EDGE);
        block(mesh, [0., -62., 0.], [15., 16., 24.], LEATHER);
        block(mesh, [-side * 7., -60., -9.], [5., 10., 7.], EDGE);
        block(mesh, [0., -62., -12.], [13., 5., 2.], EDGE);
    }
}

pub(super) fn leg(mesh: &mut Mesh, enemy: bool) {
    block(mesh, [0., -23., 0.], [19., 46., 27.], TROUSERS);
    if enemy {
        block(mesh, [2., -30., -14.], [12., 9., 2.], TORN);
        block(mesh, [3., -31., -15.], [8., 5., 2.], MOSS);
    } else {
        block(mesh, [0., -29., -13.], [16., 14., 5.], SEAM);
        block(mesh, [0., -30., -16.], [13., 9., 2.], TROUSERS);
    }
    block(mesh, [0., -47., 0.], [20., 18., 28.], LEATHER);
    block(mesh, [0., -40., 0.], [21., 5., 29.], EDGE);
    block(mesh, [0., -55., -2.], [20., 10., 32.], LEATHER);
    block(mesh, [0., -60., -2.], [21., 4., 33.], SOLE);
    block(mesh, [0., -53., -16.], [19., 6., 6.], EDGE);
}

pub(super) fn outerwear(mesh: &mut Mesh, enemy: bool) {
    if enemy {
        block(mesh, [0., 62., 2.], [53., 15., 42.], LINING);
        block(mesh, [0., 66., 2.], [55., 11., 44.], HOOD);
        block(mesh, [-10., 55., -20.], [26., 12., 6.], HOOD);
        block(mesh, [-15., 46., -20.], [12., 8., 5.], LINING);
        block(mesh, [0., 43., 20.], [47., 36., 5.], HOOD);
        for i in [0., 1., 2., 3.] {
            block(
                mesh,
                [-18. + 12. * i, 25., 20.],
                [10., 13. + 6. * (i % 3.), 5.],
                LINING,
            );
        }
        block(mesh, [14., 60., -22.], [7., 8., 4.], EDGE);
        block(mesh, [14., 60., -25.], [4., 5., 2.], FLAX);
    } else {
        block(mesh, [0., 65., -1.], [44., 10., 38.], 0xa34c2d);
        block(mesh, [0., 67., -2.], [45., 6., 39.], AMBER);
        block(mesh, [-6., 58., -18.], [10., 10., 6.], AMBER);
        block(mesh, [0., 39., 25.], [38., 46., 13.], EDGE);
        block(mesh, [0., 56., 26.], [49., 13., 16.], CANVAS);
        for side in [-1., 1.] {
            block(mesh, [side * 15., 42., 27.], [5., 44., 16.], LEATHER);
            block(mesh, [side * 15., 35., 36.], [6., 6., 3.], BRASS);
        }
    }
}

pub(super) fn portrait(mesh: &mut Mesh, enemy: bool) {
    if enemy {
        block(mesh, [0., 24., 3.], [47., 39., 42.], LINING);
        block(mesh, [0., 37., 1.], [49., 14., 51.], HOOD);
        block(mesh, [-3., 45., 6.], [37., 5., 34.], HOOD);
        block(mesh, [0., 18., -15.], [36., 28., 15.], 0x43533e);
        block(mesh, [-3., 8., -21.], [29., 11., 8.], MOSS);
        block(mesh, [0., 13., -24.], [23., 5., 3.], SOLE);
        block(mesh, [-6., 14., -26.], [5., 4., 2.], FLAX);
        block(mesh, [8., 11., -26.], [4., 4., 2.], FLAX);
        for side in [-1., 1.] {
            block(
                mesh,
                [side * 21., 18., -7.],
                [8., 29. + side * 6., 36.],
                HOOD,
            );
            block(mesh, [side * 10., 23., -23.], [14., 9., 4.], SOLE);
            block(mesh, [side * 9., 23. + side, -25.], [8., 4., 2.], 0xffc857);
            block(mesh, [side * 6., 27., -25.], [10., 4., 4.], LINING);
        }
        return;
    }
    block(mesh, [0., 21., 0.], [39., 39., 37.], SKIN);
    block(mesh, [0., 22., 13.], [42., 33., 15.], LEATHER);
    block(mesh, [0., 17., -20.], [6., 7., 5.], 0xb37650);
    block(mesh, [0., 9., -19.], [11., 2., 2.], LEATHER);
    for side in [-1., 1.] {
        block(mesh, [side * 9., 21., -19.], [9., 6., 2.], 0xfff3da);
        block(mesh, [side * 8., 21., -20.], [5., 6., 2.], SOLE);
        block(mesh, [side * 10., 26., -19.], [12., 3., 3.], LEATHER);
        block(mesh, [side * 19., 22., -9.], [4., 16., 13.], LEATHER);
        block(mesh, [side * 22., 20., -3.], [6., 16., 17.], STEEL);
        block(mesh, [side * 25., 20., -3.], [3., 10., 12.], BRASS);
    }
    block(mesh, [0., 38., 0.], [45., 13., 44.], AMBER);
    block(mesh, [0., 45., 0.], [31., 3., 35.], BRASS);
    block(mesh, [0., 45., 0.], [9., 4., 41.], AMBER);
    block(mesh, [0., 32., -3.], [49., 4., 51.], 0xcd722d);
    block(mesh, [0., 37., 0.], [46., 5., 45.], STEEL);
    block(mesh, [0., 38., -24.], [15., 12., 5.], SOLE);
    block(mesh, [0., 38., -27.], [11., 9., 3.], BRASS);
    block(mesh, [0., 38., -29.], [8., 6., 2.], 0xfff1c6);
}

pub(super) fn shoulder(mesh: &mut Mesh, enemy: bool, side: f32) {
    block(
        mesh,
        [0., -15., 0.],
        [15., 34., 21.],
        if enemy { RAG } else { CANVAS },
    );
    if enemy {
        block(
            mesh,
            [0., -4., 0.],
            [19., if side < 0. { 15. } else { 22. }, 27.],
            HOOD,
        );
        block(mesh, [side * 6., -18., 0.], [6., 14., 23.], LINING);
    } else {
        block(mesh, [0., -4., 0.], [18., 14., 26.], SEAM);
        block(mesh, [0., -14., 0.], [16., 5., 23.], AMBER);
        block(mesh, [side * 8., -4., 0.], [3., 7., 12.], BRASS);
    }
    block(
        mesh,
        [0., -30., 3.],
        [16., 10., 16.],
        if enemy { TORN } else { SEAM },
    );
}

pub(super) fn forearm(mesh: &mut Mesh, enemy: bool, side: f32) {
    block(
        mesh,
        [0., -10., 0.],
        [14., 25., 18.],
        if enemy { MOSS } else { CANVAS },
    );
    block(
        mesh,
        [0., -20., 0.],
        [16., 8., 21.],
        if enemy { TORN } else { EDGE },
    );
    block(
        mesh,
        [0., -18., 0.],
        [17., 3., 22.],
        if enemy { FLAX } else { AMBER },
    );
    block(
        mesh,
        [0., -29., 0.],
        [14., 15., 19.],
        if enemy { MOSS } else { LEATHER },
    );
    block(
        mesh,
        [-side * 7., -28., -7.],
        [6., 11., 8.],
        if enemy { 0x526939 } else { EDGE },
    );
    for i in [0., 1., 2.] {
        block(
            mesh,
            [0., -25. - 5. * i, -10.],
            [13., 4., 4.],
            if enemy { 0x899860 } else { EDGE },
        );
    }
}

pub(super) fn thigh(mesh: &mut Mesh, enemy: bool) {
    block(mesh, [0., -14., 0.], [19., 33., 24.], TROUSERS);
    block(
        mesh,
        [0., -20., 0.],
        [20., 6., 25.],
        if enemy { TORN } else { LEATHER },
    );
    block(
        mesh,
        [0., -30., -9.],
        [17., 13., 9.],
        if enemy { TORN } else { SEAM },
    );
    block(
        mesh,
        [0., -31., -14.],
        [12., 8., 3.],
        if enemy { MOSS } else { STEEL },
    );
}

pub(super) fn boot(mesh: &mut Mesh, enemy: bool) {
    block(mesh, [0., -7., 0.], [17., 19., 21.], TROUSERS);
    block(mesh, [0., -17., 0.], [19., 19., 23.], LEATHER);
    block(
        mesh,
        [0., -11., 0.],
        [20., 5., 25.],
        if enemy { TORN } else { EDGE },
    );
    block(mesh, [0., -23., -4.], [20., 10., 30.], LEATHER);
    block(mesh, [0., -29., -4.], [21., 4., 31.], SOLE);
    block(
        mesh,
        [0., -23., -18.],
        [19., 7., 5.],
        if enemy { EDGE } else { STEEL },
    );
}

pub(super) fn distant(mesh: &mut Mesh, enemy: bool) {
    let cloth = if enemy { RAG } else { CANVAS };
    block(mesh, [0., 96., 0.], [46., 68., 32.], cloth);
    block(
        mesh,
        [0., 152., if enemy { -5. } else { 0. }],
        [44., 44., 44.],
        if enemy { MOSS } else { SKIN },
    );
    block(
        mesh,
        [0., 171., 0.],
        [46., 12., 46.],
        if enemy { TORN } else { SEAM },
    );
    for side in [-1., 1.] {
        block(mesh, [side * 13.5, 36., 0.], [19., 52., 28.], TROUSERS);
        block(mesh, [side * 13.5, 10., -2.], [20., 20., 32.], LEATHER);
        block(mesh, [side * 32., 100., 0.], [16., 52., 28.], cloth);
        block(
            mesh,
            [side * 32., 65., -4.],
            [16., 18., 24.],
            if enemy { MOSS } else { LEATHER },
        );
    }
}

fn emblem(mesh: &mut Mesh, x: f32, y: f32, z: f32, normal: f32) {
    block(mesh, [x, y, z], [10., 7., 2.], CREAM);
    block(mesh, [x, y + 5., z], [6., 4., 2.], CREAM);
    block(mesh, [x + 1., y + 8., z], [3., 3., 2.], CREAM);
    block(mesh, [x - 2., y, z + normal], [2., 4., 1.], JADE);
}

pub(super) fn jacket(mesh: &mut Mesh, medic: bool) {
    // Keep the shoulder socket under the sleeve when it rotates up to wave.
    for side in [-1., 1.] {
        block(
            mesh,
            [26. * side, 60., 0.],
            [13., 12., 18.],
            if medic { JADE } else { DENIM },
        );
    }
    block(
        mesh,
        [0., 70., 0.],
        [25., 9., 26.],
        if medic { SKIN } else { 0xac704d },
    );
    block(
        mesh,
        [0., 34., 0.],
        [46., 68., 32.],
        if medic { CREAM } else { OCHRE },
    );
    block(
        mesh,
        [0., 65., 0.],
        [39., 8., 35.],
        if medic { PINE } else { RUSSET },
    );
    block(mesh, [0., 6., 0.], [47., 9., 34.], LEATHER);
    block(mesh, [0., 6., -18.], [10., 7., 3.], BRASS);
    if medic {
        block(mesh, [0., 51., 0.], [46.5, 21., 33.], JADE);
        block(mesh, [0., 36., -16.], [2., 52., 2.], PINE);
        emblem(mesh, 12., 49., -17., -1.);
        for i in [0., 1., 2., 3., 4., 5., 6., 7., 8., 9.] {
            block(
                mesh,
                [-16. + 3. * i, 65. - 6. * i, -17.5],
                [6., 6., 3.5],
                EDGE,
            );
        }
        block(mesh, [-16., 66., 0.], [6., 5., 38.], EDGE);
        block(mesh, [-16., 51., 17.], [6., 32., 3.], EDGE);
        block(mesh, [12., 7., 0.], [6., 6., 38.], EDGE);
        block(mesh, [-4., 24., 25.], [39., 30., 18.], PINE);
        block(mesh, [-4., 29., 34.], [40., 17., 4.], JADE);
        emblem(mesh, -5., 27., 37., 1.);
        for x in [-19., 11.] {
            block(mesh, [x, 23., 36.], [4., 17., 3.], EDGE);
            block(mesh, [x, 18., 38.], [4., 4., 2.], BRASS);
        }
        for x in [-14., 1.] {
            block(mesh, [x, 45., 25.], [13., 12., 12.], CREAM);
            block(mesh, [x, 45., 31.], [7., 7., 2.], FLAX);
            block(mesh, [x, 45., 32.], [4., 4., 1.], EDGE);
        }
    } else {
        block(mesh, [0., 27., 0.], [44., 34., 34.], DENIM);
        for side in [-1., 1.] {
            block(mesh, [side * 15., 52., 0.], [6., 32., 36.], DENIM);
            block(mesh, [side * 15., 44., -19.], [7., 5., 3.], BRASS);
            block(mesh, [side * 13., 10., -19.], [15., 15., 7.], EDGE);
            block(mesh, [side * 13., 15., -23.], [16., 6., 3.], LEATHER);
            block(mesh, [side * 13., 13., -25.], [3., 3., 2.], BRASS);
        }
        block(mesh, [0., 31., -18.], [23., 14., 4.], STEEL);
        block(mesh, [0., 36., -20.], [24., 4., 2.], FLAX);
        block(mesh, [6., 40., -19.], [3., 6., 2.], RUSSET);
        block(mesh, [-10., 25., 20.], [5., 36., 5.], IRON);
        block(mesh, [-10., 42., 20.], [15., 5., 6.], IRON);
        for x in [-15., -5.] {
            block(mesh, [x, 48., 20.], [5., 8., 6.], IRON);
        }
        block(mesh, [10., 26., 20.], [4., 29., 4.], IRON);
        block(mesh, [10., 39., 20.], [8., 15., 8.], RUSSET);
        block(mesh, [0., 15., 23.], [42., 20., 12.], LEATHER);
        block(mesh, [0., 22., 29.], [43., 6., 3.], EDGE);
        for x in [-17., 0., 17.] {
            block(mesh, [x, 15., 30.], [3., 18., 3.], BRASS);
        }
    }
}

pub(super) fn face(mesh: &mut Mesh, medic: bool) {
    let hair = if medic { CHESTNUT } else { CURL };
    block(
        mesh,
        [0., 21., 0.],
        [39., 39., 37.],
        if medic { SKIN } else { 0xac704d },
    );
    block(
        mesh,
        [0., 17., -20.],
        [6., 7., 5.],
        if medic { 0xb37650 } else { 0x915438 },
    );
    block(mesh, [0., 9., -19.], [10., 2., 2.], LEATHER);
    block(mesh, [0., 35., 0.], [42., 13., 40.], hair);
    block(mesh, [0., 23., 15.], [42., 27., 11.], hair);
    for side in [-1., 1.] {
        block(mesh, [side * 6., 10., -19.], [3., 2., 2.], LEATHER);
        block(mesh, [side * 9., 21., -19.], [9., 6., 2.], 0xfff3da);
        block(mesh, [side * 8., 21., -20.], [5., 6., 2.], SOLE);
        block(mesh, [side * 10., 26., -19.], [11., 2., 3.], hair);
        block(mesh, [side * 20., 24., -8.], [4., 14., 10.], hair);
        block(
            mesh,
            [side * 20., 19., 0.],
            [4., 8., 7.],
            if medic { SKIN } else { 0xac704d },
        );
    }
    if medic {
        block(mesh, [0., 39., 0.], [44., 12., 42.], CREAM);
        block(mesh, [0., 35., 0.], [45., 6., 43.], JADE);
        block(mesh, [0., 45., 0.], [35., 4., 34.], CREAM);
        block(mesh, [0., 33., -23.], [40., 3., 9.], PINE);
        block(mesh, [0., 30., 23.], [12., 10., 7.], JADE);
        block(mesh, [0., 26., 31.], [19., 21., 13.], hair);
        block(mesh, [0., 13., 32.], [13., 8., 10.], hair);
    } else {
        for x in [-15., -5., 5., 15.] {
            block(mesh, [x, 42., 0.], [11., 7. + (x + 15.) % 3., 37.], hair);
        }
        block(mesh, [0., 34., 0.], [45., 7., 44.], LEATHER);
        block(mesh, [0., 34., -23.], [41., 5., 5.], IRON);
        for side in [-1., 1.] {
            block(mesh, [side * 11., 35., -24.], [18., 15., 7.], SOLE);
            block(mesh, [side * 11., 35., -28.], [14., 11., 3.], GLASS);
            block(mesh, [side * 11. - 3., 37., -30.], [5., 3., 1.], CREAM);
            block(mesh, [side * 22., 24., 0.], [6., 19., 17.], DENIM);
            block(mesh, [side * 25., 23., 0.], [4., 15., 13.], OCHRE);
        }
    }
}

pub(super) fn far_body(mesh: &mut Mesh, medic: bool) {
    block(
        mesh,
        [0., 96., 0.],
        [46., 68., 32.],
        if medic { CREAM } else { OCHRE },
    );
    block(
        mesh,
        [0., 151., 0.],
        [40., 41., 38.],
        if medic { SKIN } else { 0xac704d },
    );
    block(
        mesh,
        [0., 153., 15.],
        [42., 28., 12.],
        if medic { CHESTNUT } else { CURL },
    );
    block(mesh, [0., 140., -20.], [11., 2., 3.], LEATHER);
    block(
        mesh,
        [0., 169., 0.],
        [44., 15., 43.],
        if medic { CREAM } else { CURL },
    );
    if medic {
        block(mesh, [12., 113., -18.], [9., 11., 2.], CREAM);
        block(mesh, [0., 165., -3.], [45., 6., 47.], JADE);
        block(mesh, [0., 154., 27.], [17., 23., 16.], CHESTNUT);
        block(mesh, [0., 113., 0.], [47., 21., 34.], JADE);
        block(mesh, [-4., 86., 26.], [39., 30., 20.], PINE);
        block(mesh, [-6., 107., 25.], [28., 12., 12.], CREAM);
    } else {
        block(mesh, [0., 165., -24.], [40., 12., 11.], SOLE);
        block(mesh, [0., 88., 0.], [44., 34., 34.], DENIM);
        block(mesh, [0., 77., 23.], [42., 20., 13.], LEATHER);
        block(mesh, [-10., 100., 20.], [7., 26., 6.], IRON);
    }
    for side in [-1., 1.] {
        block(mesh, [side * 9., 151., -20.], [6., 6., 3.], SOLE);
        if !medic {
            block(mesh, [side * 10., 165., -30.], [14., 9., 2.], GLASS);
            block(mesh, [side * 23., 153., 0.], [6., 16., 14.], OCHRE);
            block(mesh, [side * 15., 114., -17.], [6., 33., 4.], DENIM);
        }
        block(mesh, [side * 13.5, 36., 0.], [19., 52., 26.], TROUSERS);
        block(mesh, [side * 13.5, 10., -3.], [20., 20., 30.], LEATHER);
        block(
            mesh,
            [side * 32., 102., 0.],
            [16., 52., 24.],
            if medic { JADE } else { OCHRE },
        );
        block(
            mesh,
            [side * 32., 68., -5.],
            [15., 18., 20.],
            if medic { SKIN } else { LEATHER },
        );
    }
}

pub(super) fn sleeve(mesh: &mut Mesh, medic: bool, side: f32) {
    block(
        mesh,
        [0., -15., 0.],
        [15., 34., 21.],
        if medic { CREAM } else { OCHRE },
    );
    block(
        mesh,
        [0., -5., 0.],
        [17., 16., 25.],
        if medic { JADE } else { DENIM },
    );
    block(
        mesh,
        [0., -15., 0.],
        [16., 4., 23.],
        if medic { PINE } else { FLAX },
    );
    block(
        mesh,
        [0., -30., 3.],
        [15.8, 10., 16.],
        if medic { PINE } else { RUSSET },
    );
    if medic {
        block(mesh, [side * 8., -5., 0.], [2., 10., 10.], CREAM);
        block(mesh, [side * 9., -5., 0.], [1., 6., 4.], JADE);
    } else {
        block(mesh, [side * 8., -6., 0.], [2., 4., 17.], OCHRE);
    }
}

pub(super) fn glove(mesh: &mut Mesh, medic: bool, side: f32) {
    block(
        mesh,
        [0., -10., 0.],
        [14., 25., 18.],
        if medic { JADE } else { OCHRE },
    );
    block(
        mesh,
        [0., -19., 0.],
        [16., 8., 21.],
        if medic { CREAM } else { LEATHER },
    );
    block(
        mesh,
        [0., -16., 0.],
        [17., 3., 22.],
        if medic { PINE } else { BRASS },
    );
    let palm = if medic { SKIN } else { EDGE };
    block(mesh, [0., -29., 0.], [14., 15., 18.], palm);
    block(mesh, [-side * 7., -28., -7.], [5., 10., 7.], palm);
    for i in [0., 1., 2.] {
        block(
            mesh,
            [0., -25. - 5. * i, -9.],
            [13., 3.5, 3.],
            if medic { 0xba7954 } else { LEATHER },
        );
        block(
            mesh,
            [0., -25. - 5. * i, 9.],
            [12., 3.5, 2.],
            if medic { 0xcb8962 } else { LEATHER },
        );
    }
}
