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
    SimplePlayer,
    SimpleEnemy,
    FarPlayer,
    FarEnemy,
    FarMedic,
    FarMechanic,
    LegacyPlayer,
    LegacyEnemy,
}

impl Rig {
    pub const ALL: [Self; 12] = [
        Self::Worker,
        Self::Undead,
        Self::Medic,
        Self::Mechanic,
        Self::SimplePlayer,
        Self::SimpleEnemy,
        Self::FarPlayer,
        Self::FarEnemy,
        Self::FarMedic,
        Self::FarMechanic,
        Self::LegacyPlayer,
        Self::LegacyEnemy,
    ];

    pub fn count(self) -> usize {
        match self {
            Self::Worker | Self::Undead | Self::Medic | Self::Mechanic => 10,
            Self::SimplePlayer | Self::SimpleEnemy => 6,
            _ => 1,
        }
    }

    fn select(kind: Kind, far: bool, v6: bool, detailed: bool) -> Self {
        match (kind, far, v6, detailed) {
            (Kind::Aid, false, ..) => Self::Medic,
            (Kind::Crew, false, ..) => Self::Mechanic,
            (Kind::Aid, true, ..) => Self::FarMedic,
            (Kind::Crew, true, ..) => Self::FarMechanic,
            (Kind::Player, _, false, _) => Self::LegacyPlayer,
            (Kind::Zombie, _, false, _) => Self::LegacyEnemy,
            (Kind::Player, true, ..) => Self::FarPlayer,
            (Kind::Zombie, true, ..) => Self::FarEnemy,
            (Kind::Player, false, true, true) => Self::Worker,
            (Kind::Zombie, false, true, true) => Self::Undead,
            (Kind::Player, false, true, false) => Self::SimplePlayer,
            (Kind::Zombie, false, true, false) => Self::SimpleEnemy,
        }
    }

    pub fn mesh(self, index: usize) -> Mesh {
        assert!(index < self.count());
        let mut m = Mesh::default();
        let enemy = matches!(
            self,
            Self::Undead | Self::SimpleEnemy | Self::LegacyEnemy | Self::FarEnemy
        );
        let side = if index.is_multiple_of(2) { -1. } else { 1. };
        match self {
            Self::FarPlayer | Self::FarEnemy => w::distant(&mut m, enemy),
            Self::FarMedic | Self::FarMechanic => w::far_body(&mut m, self == Self::FarMedic),
            Self::LegacyPlayer | Self::LegacyEnemy => legacy(&mut m, enemy),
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
            Self::SimplePlayer | Self::SimpleEnemy => match index {
                0 => w::torso(&mut m, enemy),
                1 => w::head(&mut m, enemy),
                2 | 3 => w::arm(&mut m, enemy, side),
                _ => w::leg(&mut m, enemy),
            },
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

fn legacy(m: &mut Mesh, enemy: bool) {
    let skin = if enemy {
        [0.45, 0.57, 0.33]
    } else {
        [0.78, 0.63, 0.47]
    };
    let shirt = if enemy {
        [0.46, 0.35, 0.30]
    } else {
        [0.35, 0.57, 0.59]
    };
    let mut cube = |corner: [f32; 3], size: [f32; 3], color: [f32; 3]| {
        let size = Vec3::from(size);
        m.cube(Vec3::from(corner) + size * 0.5, size, color.into());
    };
    cube([-0.22, 1.30, -0.22], [0.44; 3], skin);
    cube([-0.23, 0.62, -0.16], [0.46, 0.68, 0.32], shirt);
    for x in [-0.23, 0.04] {
        cube([x, 0., -0.15], [0.19, 0.62, 0.30], [0.23, 0.29, 0.33]);
    }
    for x in [-0.40, 0.24] {
        cube([x, 0.68, -0.14], [0.16, 0.58, 0.28], shirt);
        cube([x, 0.56, -0.14], [0.16, 0.16, 0.28], skin);
    }
    cube([-0.23, 1.65, -0.23], [0.46, 0.12, 0.46], [0.22, 0.21, 0.18]);
    for x in [-0.14, 0.07] {
        cube([x, 1.49, -0.231], [0.07, 0.06, 0.02], [0.10, 0.12, 0.10]);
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
            let rig = Rig::select(s.kind, person.far, self.v6, self.articulated);
            let joints = &mut transforms[..rig.count()];
            person.pose(eye, rig.count() == 10, joints);
            emit(rig, joints);
            counts.add(s.kind, person.far);
        }
        counts
    }
}
