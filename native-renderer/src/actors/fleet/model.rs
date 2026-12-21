//! Vehicle modules in centimetres, relative to the axle, engine bay, seat or cargo mount.
use super::super::Mesh;
use super::render::{Finish, Key};
use glam::{vec3 as v, Mat3, Vec3};
use std::f32::consts::TAU;

const X_AXIS: Mat3 = Mat3::from_cols(Vec3::NEG_Y, Vec3::X, Vec3::Z);
const Z_AXIS: Mat3 = Mat3::from_cols(Vec3::X, Vec3::Z, Vec3::NEG_Y);
const fn rgb(hex: u32) -> Vec3 {
    let [_, r, g, b] = hex.to_be_bytes();
    v(r as f32 / 255., g as f32 / 255., b as f32 / 255.)
}

const STEEL: Vec3 = rgb(0xaabcc2);
const IRON: Vec3 = rgb(0x394951);
const RUBBER: Vec3 = rgb(0x24292d);
const BRASS: Vec3 = rgb(0xd6a354);
const OAK: Vec3 = rgb(0xb47c4c);
const EDGE: Vec3 = rgb(0xe5b783);
const HIDE: Vec3 = rgb(0x88482f);
const RUST: Vec3 = rgb(0xb34323);

struct Builder {
    mesh: Mesh,
    finish: Finish,
}

impl Builder {
    fn color(&self, c: Vec3) -> Vec3 {
        match self.finish {
            Finish::Sound => c,
            Finish::Worn => c.lerp(rgb(0x94512d), 0.24),
            Finish::Broken => c.lerp(rgb(0x662d23), 0.52),
        }
    }
    fn block(&mut self, p: Vec3, size: Vec3, c: Vec3) {
        self.rotated(p, size, c, Mat3::IDENTITY);
    }
    fn rotated(&mut self, p: Vec3, size: Vec3, c: Vec3, axes: Mat3) {
        self.mesh
            .rotated(p * 0.01, size * 0.01, self.color(c), axes);
    }
    fn tube(&mut self, p: Vec3, diameter: f32, length: f32, c: Vec3, axes: Mat3) {
        self.mesh.cylinder::<16>(
            p * 0.01,
            diameter * 0.01,
            length * 0.01,
            self.color(c),
            axes,
        );
    }
    fn pedal(&mut self) {
        self.block(Vec3::ZERO, v(12., 4., 10.), RUBBER);
        self.block(v(0., 0., -5.2), v(9., 2., 0.5), BRASS);
    }
    fn frame(&mut self) {
        for side in [-1., 1.] {
            let x = side * 31.;
            self.block(v(x, 19., 0.), v(10., 12., 204.), OAK);
            self.block(v(x + side * 4., 25.5, 0.), v(2., 1., 201.), EDGE);
            self.block(v(x, 13., 0.), v(11., 2., 202.), IRON);
            self.block(v(0., 21., side * 105.), v(92., 10., 7.), IRON);
            self.block(v(0., 26.5, side * 106.), v(93., 1., 7.), STEEL);
            for rail in [-31., 31.] {
                self.block(v(rail, 20., side * 76.), v(13., 16., 15.), IRON);
                self.block(v(rail, 21., side * 97.), v(12., 14., 7.), STEEL);
                self.tube(v(rail, 21., side * 109.), 4., 2., BRASS, Z_AXIS);
            }
            for z in [32., 58., 92.] {
                self.block(v(0., 21., z * side), v(53., 10., 8.), IRON);
            }
            self.block(v(0., 28., side * 44.), v(73., 4., 4.), STEEL);
            for bolt in [-31., 31.] {
                self.block(
                    v(bolt * 0.88, 28., side * 74.),
                    v(18., 4., 50.),
                    STEEL * 0.76,
                );
                for z in [54., 94.] {
                    self.tube(v(bolt, 30.6, side * z), 3.5, 1.2, BRASS, Mat3::IDENTITY);
                }
            }
            self.block(v(side * 40., 18., 0.), v(8., 6., 62.), IRON);
            self.block(v(side * 41., 22., 0.), v(10., 2., 60.), STEEL);
            for z in [-24., -12., 0., 12., 24.] {
                self.block(v(side * 41., 23.5, z), v(9., 1., 4.), RUBBER);
            }
        }
        for x in [-30., -20., -10., 0., 10., 20., 30.] {
            self.block(
                v(x, 28., 0.),
                v(9.7, 4., 84.),
                if x % 20. != 0. { OAK * 0.9 } else { OAK },
            );
            self.block(v(x + 3., 30.1, 27.), v(1., 0.2, 21.), EDGE);
        }
    }
    fn stands(&mut self) {
        for x in [-31., 31.] {
            self.block(v(x, -17., 0.), v(8., 10., 9.), STEEL);
            self.block(v(x, -23., 0.), v(16., 4., 20.), IRON);
            self.block(v(x, -14., 0.), v(12., 3., 13.), BRASS);
        }
    }
    fn beam(&mut self) {
        self.tube(Vec3::ZERO, 6., 116., IRON, X_AXIS);
        for side in [-1., 1.] {
            self.tube(v(side * 41., 0., 0.), 9., 6., STEEL, X_AXIS);
            self.tube(v(side * 45., 0., 0.), 10., 2., BRASS, X_AXIS);
        }
    }
    fn wheel(&mut self) {
        self.tube(Vec3::ZERO, 46., 15., RUBBER, X_AXIS);
        for i in 0..32 {
            let i = i as f32;
            let turn = Mat3::from_rotation_x(i * TAU / 32.0);
            let color = if i % 2. != 0. {
                rgb(0x343a3d)
            } else {
                rgb(0x2c3135)
            };
            self.rotated(turn * v(0., 23.81, 0.), v(16., 2.2, 4.2), color, turn);
        }
        self.tube(Vec3::ZERO, 35., 16., STEEL, X_AXIS);
        self.tube(Vec3::ZERO, 30., 17., IRON, X_AXIS);
        for i in 0..8 {
            let i = i as f32;
            if self.finish == Finish::Broken && [1., 2., 6.].contains(&i) {
                continue;
            }
            let turn = Mat3::from_rotation_x(i * TAU / 8.0);
            self.rotated(turn * v(0., 10., 0.), v(18., 11., 3.), STEEL, turn);
        }
        self.tube(
            Vec3::ZERO,
            14.,
            19.,
            if self.finish != Finish::Broken {
                BRASS
            } else {
                RUST
            },
            X_AXIS,
        );
        self.tube(Vec3::ZERO, 9., 21., IRON, X_AXIS);
        self.tube(Vec3::ZERO, 5., 23., STEEL, X_AXIS);
        for side in [-1., 1.] {
            self.block(v(side * 8.5, 17., 0.), v(1.5, 5., 3.), BRASS);
            if self.finish == Finish::Broken {
                self.rotated(
                    v(side * 9.5, 9., 9.),
                    v(1., 18., 4.),
                    RUST,
                    Mat3::from_rotation_x(0.78),
                );
            }
        }
    }
    fn crank(&mut self) {
        for side in [-1., 1.] {
            self.block(v(side * 5., side * 3., 0.), v(2., 8., 2.), STEEL);
            self.tube(v(side * 9., side * 6., 0.), 2., 8., BRASS, X_AXIS);
        }
    }
    fn seat(&mut self, riding: bool) {
        let broken = self.finish == Finish::Broken;
        self.block(v(0., 3., 7.), v(40., 6., 32.), IRON);
        self.tube(v(0., 17., 7.), 13., 22., STEEL, Mat3::IDENTITY);
        self.tube(v(0., 26., 7.), 16., 4., BRASS, Mat3::IDENTITY);
        self.block(v(0., 30., 6.), v(46., 5., 40.), OAK);
        self.block(v(0., 36., 5.), v(45., 7., 39.), HIDE);
        for side in [-1., 1.] {
            self.block(v(side * 16., 53., 27.), v(4., 49., 4.), IRON);
            self.block(v(side * 19., 37., 5.), v(5., 8., 38.), rgb(0xaf6744));
        }
        for i in 0..3 {
            let i = i as f32;
            if broken && i == 1. {
                continue;
            }
            self.block(v(0., 46. + i * 12., 23.), v(44., 11., 5.), HIDE);
        }
        self.block(
            v(0., 79., 24.),
            v(47., 6., 11.),
            if !broken { EDGE } else { RUST },
        );
        self.tube(
            v(0., 4., -31.),
            if riding { 7. } else { 11. },
            8.,
            IRON,
            Mat3::IDENTITY,
        );
        if riding {
            self.tube(v(0., 36., -31.), 5., 72., STEEL, Mat3::IDENTITY);
            self.block(v(0., 72., -36.5), v(5., 5., 16.), IRON);
            self.tube(v(0., 77., -42.), 4., 12., STEEL, Mat3::IDENTITY);
            self.tube(v(0., 12., -31.), 5., 10., IRON, X_AXIS);
            self.tube(v(0., 83., -42.), 4., 64., BRASS, X_AXIS);
            for side in [-1., 1.] {
                self.tube(v(side * 27., 83., -42.), 5.5, 16., RUBBER, X_AXIS);
                self.tube(v(side * 35., 83., -42.), 6., 1., BRASS, X_AXIS);
                self.tube(v(side * 18., 83., -42.), 6., 2., STEEL, X_AXIS);
            }
            return;
        }
        self.tube(v(0., 34., -31.), 5., 68., STEEL, Mat3::IDENTITY);
        self.tube(v(0., 12., -31.), 6., 23., IRON, X_AXIS);
        self.tube(v(0., 68., -31.), 4., 64., BRASS, X_AXIS);
        for side in [-1., 1.] {
            self.block(v(side * 11., 12. + side * 4., -31.), v(3., 11., 3.), STEEL);
            self.block(
                v(side * 17., 12. + side * 8., -31.),
                v(12., 4., 10.),
                RUBBER,
            );
            self.block(v(side * 17., 12. + side * 8., -36.2), v(9., 2., 0.5), BRASS);
            self.tube(v(side * 26., 68., -31.), 5.5, 14., RUBBER, X_AXIS);
            self.tube(v(side * 18., 68., -31.), 6., 2., STEEL, X_AXIS);
        }
    }
    fn engine(&mut self) {
        let broken = self.finish == Finish::Broken;
        self.block(v(0., 4., 0.), v(58., 8., 49.), IRON);
        self.block(v(0., 20., 0.), v(52., 25., 46.), rgb(0x40736e));
        self.block(v(0., 32., 0.), v(55., 4., 49.), BRASS);
        self.block(v(0., 38., 0.), v(51., 8., 44.), IRON);
        for x in [-16., 0., 16.] {
            if broken && x == 0. {
                continue;
            }
            self.block(v(x, 49., 0.), v(12., 14., 28.), STEEL);
            for h in [45., 49., 53.] {
                self.block(v(x, h, 0.), v(14., 2., 32.), IRON);
            }
            self.block(v(x, 57., 0.), v(14., 4., 31.), STEEL.lerp(Vec3::ONE, 0.15));
            self.tube(v(x, 60., 0.), 6., 2., BRASS, Mat3::IDENTITY);
        }
        self.tube(v(11., 19., -25.), 24., 5., STEEL, Z_AXIS);
        self.tube(v(11., 19., -28.), 19., 2., IRON, Z_AXIS);
        self.tube(v(11., 19., -30.), 8., 4., BRASS, Z_AXIS);
        for x in [-22., -17., -12., -7.] {
            self.block(v(x, 19., -24.), v(3., 19., 3.), RUBBER);
        }
        for side in [-1., 1.] {
            self.tube(v(side * 20., 37., -24.), 11., 6., IRON, Z_AXIS);
            self.tube(v(side * 20., 37., -28.), 9., 2., rgb(0xffe4a7), Z_AXIS);
            for h in [13., 20., 27.] {
                self.block(v(side * 26., h, 0.), v(4., 3., 35.), STEEL * 0.76);
            }
        }
        self.tube(v(29., 35., 6.), 8., 12., IRON, X_AXIS);
        let height = if broken { 17. } else { 44. };
        self.tube(
            v(32., 35. + height * 0.5, 6.),
            6.,
            height,
            STEEL,
            Mat3::IDENTITY,
        );
        self.tube(
            v(32., 35. + height, 6.),
            9.,
            4.,
            if broken { RUST } else { IRON },
            Mat3::IDENTITY,
        );
        self.tube(v(32., 37. + height, 6.), 6., 1., RUBBER, Mat3::IDENTITY);
    }
    fn cargo(&mut self) {
        let broken = self.finish == Finish::Broken;
        self.block(v(0., 4., 0.), v(54., 8., 46.), IRON);
        self.block(v(0., 15., 0.), v(80., 14., 52.), OAK * 0.70);
        self.block(v(0., 25., 0.), v(112., 6., 62.), IRON);
        for x in [-50., -40., -30., -20., -10., 0., 10., 20., 30., 40., 50.] {
            self.block(v(x, 29., 0.), v(9.7, 2., 58.), OAK);
        }
        for side in [-1., 1.] {
            for i in 0..3 {
                let i = i as f32;
                let wood = if i != 1. { OAK } else { OAK * 0.84 };
                if broken && i == 1. {
                    continue;
                }
                self.block(v(0., 36. + i * 12., side * 29.), v(108., 11.5, 4.), wood);
                self.block(v(side * 52., 36. + i * 12., 0.), v(4., 11.5, 54.), wood);
            }
            self.block(v(0., 67., side * 29.), v(109., 3., 5.), EDGE);
            self.block(v(side * 52., 67., 0.), v(5., 3., 53.), EDGE);
            self.block(v(side * 54.2, 62., -6.), v(0.5, 1., 26.), EDGE);
            self.block(v(side * 54.2, 34., 9.), v(0.5, 0.7, 19.), OAK * 0.65);
            self.rotated(
                v(side * 54.5, 48., 0.),
                v(1.5, 5., 45.),
                EDGE,
                Mat3::from_rotation_x(-0.65),
            );
            self.rotated(
                v(0., 48., side * 32.),
                v(90., 5., 2.),
                EDGE,
                Mat3::from_rotation_z(0.35),
            );
            for x in [-51., 51.] {
                self.block(v(x, 48., side * 29.), v(9., 43., 9.), STEEL * 0.74);
                for h in [33., 62.] {
                    self.tube(v(x, h, side * 34.), 4., 2., BRASS, Z_AXIS);
                }
                self.block(v(x, 70., side * 29.), v(10., 2., 10.), STEEL);
            }
            self.block(v(side * 44., 25., 31.), v(12., 4., 2.), rgb(0xc23c25));
        }
    }
}

impl Key {
    pub(crate) fn mesh(self) -> Mesh {
        let finish = match self {
            Self::Frame | Self::Stands => Finish::Sound,
            Self::Beam(f)
            | Self::Wheel(f)
            | Self::Seat(f)
            | Self::Engine(f)
            | Self::Cargo(f)
            | Self::RidingSeat(f)
            | Self::Crank(f)
            | Self::Pedal(f) => f,
            Self::Driver(i) => return super::rider::mesh(i),
        };
        let mut b = Builder {
            mesh: Mesh::default(),
            finish,
        };
        match self {
            Self::Frame => b.frame(),
            Self::Stands => b.stands(),
            Self::Beam(_) => b.beam(),
            Self::Wheel(_) => b.wheel(),
            Self::Seat(_) => b.seat(false),
            Self::Engine(_) => b.engine(),
            Self::Cargo(_) => b.cargo(),
            Self::RidingSeat(_) => b.seat(true),
            Self::Crank(_) => b.crank(),
            Self::Pedal(_) => b.pedal(),
            Self::Driver(_) => unreachable!(),
        }
        b.mesh
    }
}
