//! One static indexed mesh per joint and outfit. Instance rows vary with pose.
use super::{wardrobe as w, Actors, Kind, Mesh};
use crate::Bounds;
use glam::{Mat4, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rig {
    Worker,
    Undead,
    Medic,
    Mechanic,
    FarPlayer,
    FarEnemy,
    FarMedic,
    FarMechanic,
}

impl Rig {
    pub const ALL: [Self; 8] = [
        Self::Worker,
        Self::Undead,
        Self::Medic,
        Self::Mechanic,
        Self::FarPlayer,
        Self::FarEnemy,
        Self::FarMedic,
        Self::FarMechanic,
    ];

    pub fn count(self) -> usize {
        match self {
            Self::Worker | Self::Undead | Self::Medic | Self::Mechanic => 10,
            _ => 1,
        }
    }

    fn select(kind: Kind, far: bool) -> Self {
        match (kind, far) {
            (Kind::Aid, false) => Self::Medic,
            (Kind::Crew, false) => Self::Mechanic,
            (Kind::Aid, true) => Self::FarMedic,
            (Kind::Crew, true) => Self::FarMechanic,
            (Kind::Player, true) => Self::FarPlayer,
            (Kind::Zombie, true) => Self::FarEnemy,
            (Kind::Player, false) => Self::Worker,
            (Kind::Zombie, false) => Self::Undead,
        }
    }

    pub fn mesh(self, index: usize) -> Mesh {
        assert!(index < self.count());
        let mut m = Mesh::default();
        let enemy = matches!(self, Self::Undead | Self::FarEnemy);
        let side = if index.is_multiple_of(2) { -1. } else { 1. };
        match self {
            Self::FarPlayer | Self::FarEnemy => w::distant(&mut m, enemy),
            Self::FarMedic | Self::FarMechanic => w::far_body(&mut m, self == Self::FarMedic),
            Self::Medic | Self::Mechanic => {
                let medic = self == Self::Medic;
                match index {
                    0 => w::jacket(&mut m, medic),
                    1 => w::face(&mut m, medic),
                    2 | 3 => w::sleeve(&mut m, medic, side),
                    4 | 5 => w::thigh(&mut m, false),
                    6 | 7 => w::glove(&mut m, medic, side),
                    _ => w::boot(&mut m, false),
                }
            }
            Self::Worker | Self::Undead => match index {
                0 => {
                    w::torso(&mut m, enemy);
                    w::outerwear(&mut m, enemy);
                }
                1 => w::portrait(&mut m, enemy),
                2 | 3 => w::shoulder(&mut m, enemy, side),
                4 | 5 => w::thigh(&mut m, enemy),
                6 | 7 => w::forearm(&mut m, enemy, side),
                _ => w::boot(&mut m, enemy),
            },
        }
        m
    }
}

impl Actors {
    pub(crate) fn visit(
        &self,
        eye: Vec3,
        visible: impl Fn(Bounds) -> bool,
        mut emit: impl FnMut(Rig, &[Mat4]),
    ) -> super::Counts {
        let mut counts = super::Counts::default();
        let mut transforms = [Mat4::IDENTITY; 10];
        for person in self.people.values() {
            let s = person.sample;
            let center = s.feet + Vec3::Y;
            let extent = Vec3::splat(1.6);
            if !visible(Bounds {
                min: center - extent,
                max: center + extent,
            }) {
                continue;
            }
            let rig = Rig::select(s.kind, person.far);
            let joints = &mut transforms[..rig.count()];
            person.pose(eye, joints);
            emit(rig, joints);
            counts.add(s.kind, person.far);
        }
        counts
    }
}
