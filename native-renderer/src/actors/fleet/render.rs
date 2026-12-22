use super::{rider, Actors, Cart, FleetDraws};
use crate::Bounds;
use glam::{vec3, Mat4, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Finish {
    Sound,
    Worn,
    Broken,
}
impl Finish {
    fn from_hp(hp: u8) -> Self {
        match hp {
            100 => Self::Sound,
            0 => Self::Broken,
            _ => Self::Worn,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Key {
    Frame,
    Stands,
    Beam(Finish),
    Wheel(Finish),
    Seat(Finish),
    Engine(Finish),
    Cargo(Finish),
    RidingSeat(Finish),
    Crank(Finish),
    Pedal(Finish),
    Driver(usize),
}
impl Key {
    pub(crate) fn catalog() -> impl Iterator<Item = Self> {
        use Finish::*;
        use Key::*;
        [Frame, Stands]
            .into_iter()
            .chain(
                [Sound, Worn, Broken]
                    .into_iter()
                    .flat_map(|f| [Beam(f), Wheel(f), Seat(f), Engine(f), Cargo(f)]),
            )
            .chain(
                [Sound, Worn]
                    .into_iter()
                    .flat_map(|f| [RidingSeat(f), Crank(f), Pedal(f)]),
            )
            .chain((0..rider::JOINTS).map(Driver))
    }
}

pub(super) const SPINDLE: Vec3 = vec3(0., 0.12, -0.31);
pub(super) const THROW: Vec3 = vec3(0.17, 0.06, 0.);

impl Cart {
    pub(super) fn visit(&self, eye: Vec3, viewer: u32, emit: &mut impl FnMut(Key, Mat4)) {
        let s = self.state;
        let root = Mat4::from_translation(s.anchor - eye) * Mat4::from_rotation_y(-s.yaw);
        let mount = |y, z| root * Mat4::from_translation(vec3(0., y, z));
        emit(Key::Frame, root);
        for (i, z) in [-0.76, 0.76].into_iter().enumerate() {
            let axle = mount(0.25, z);
            if let Some(hp) = s.hp[i] {
                let f = Finish::from_hp(hp);
                emit(Key::Beam(f), axle);
                for x in [-0.58, 0.58] {
                    emit(
                        Key::Wheel(f),
                        axle * Mat4::from_translation(Vec3::X * x)
                            * Mat4::from_rotation_x(self.wheels[i]),
                    );
                }
            } else {
                emit(Key::Stands, axle);
            }
        }
        if let Some(hp) = s.hp[3] {
            emit(Key::Engine(Finish::from_hp(hp)), mount(0.30, -0.74));
        }
        if let Some(hp) = s.hp[4] {
            emit(Key::Cargo(Finish::from_hp(hp)), mount(0.30, 0.74));
        }
        let Some(hp) = s.hp[2] else { return };
        let f = Finish::from_hp(hp);
        let seat = mount(0.30, 0.);
        let Some(driver) = s.driver else {
            emit(Key::Seat(f), seat);
            return;
        };
        emit(Key::RidingSeat(f), seat);
        let crank = Mat4::from_translation(SPINDLE) * Mat4::from_rotation_x(self.crank);
        emit(Key::Crank(f), seat * crank);
        let feet = [-THROW, THROW].map(|offset| crank.transform_point3(offset));
        for pedal in feet {
            emit(Key::Pedal(f), seat * Mat4::from_translation(pedal));
        }
        if driver.player_id != viewer {
            let pose = rider::pose(driver, s.yaw, feet);
            for (i, matrix) in pose.into_iter().enumerate() {
                emit(Key::Driver(i), seat * matrix);
            }
        }
    }
}

impl Actors {
    pub(crate) fn visit_fleet(
        &self,
        eye: Vec3,
        visible: impl Fn(Bounds) -> bool,
        mut emit: impl FnMut(Key, Mat4),
    ) -> FleetDraws {
        let mut stats = FleetDraws::default();
        let Some(source) = self.source else {
            return stats;
        };
        for cart in self.fleet.values() {
            let center = cart.state.anchor + Vec3::Y;
            let extent = vec3(1.4, 1.25, 1.4);
            if !visible(Bounds {
                min: center - extent,
                max: center + extent,
            }) {
                continue;
            }
            stats.vehicles += 1;
            if let Some(driver) = cart.state.driver {
                stats.occupied += 1;
                stats.riders += usize::from(driver.player_id != source.player);
            }
            cart.visit(eye, source.player, &mut |key, matrix| {
                stats.parts += 1;
                emit(key, matrix);
            });
        }
        stats
    }
}
