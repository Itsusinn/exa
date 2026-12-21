mod ownership;
pub use ownership::*;

use serde::{Deserialize, Serialize};

/* Keep column validity and the edge constant together.
 * Origin Rust: pub const CHUNK_EDGE: i32 = 16;
 */
mod column;
pub use column::*;
/// Legacy spawn area's dimensions; not the streaming world's horizontal bounds.
pub const WORLD_SIZE: [i32; 3] = [64, 32, 64];
pub use exa_model::{valid_voxel, WORLD_HEIGHT, WORLD_LIMIT};
pub const SECTIONS_PER_COLUMN: usize = (WORLD_HEIGHT / CHUNK_EDGE) as usize;
pub const MAX_LOADED_SECTIONS: usize = 49 * SECTIONS_PER_COLUMN;
mod input;
pub use input::*;
pub const VIEW_RADIUS: i32 = 3;
pub fn valid_position(p: [f32; 3]) -> bool {
    p.iter().all(|v| v.is_finite()) && valid_voxel(p.map(|v| v.floor() as i32))
}
pub fn column_at(p: [f32; 3]) -> [i32; 2] {
    [p[0], p[2]].map(|v| (v / CHUNK_EDGE as f32).floor() as i32)
}
/* Use the shared two-axis check.
 * Origin Rust: pub fn valid_column(c: [i32; 2]) -> bool {
 *     c.iter()
 *         .all(|v| (-WORLD_LIMIT / CHUNK_EDGE..WORLD_LIMIT / CHUNK_EDGE).contains(v))
 * }
 */
pub use exa_model::block::*;
pub const CONTAINER_REACH: f32 = 3.5;
pub const BLOCK_REACH: f32 = 4.5;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlockEdit {
    /// The first block hit by the crosshair, not an arbitrary placement position.
    pub target: [i32; 3],
    pub expected: u8,
    pub yaw: f32,
    pub pitch: f32,
    pub place: bool,
    pub slot: u8,
    pub inventory_revision: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ContainerCommand {
    Open {
        position: [i32; 3],
    },
    Close,
    Transfer {
        position: [i32; 3],
        revision: u64,
        inventory_revision: u64,
        slot: u8,
        target: Option<u8>,
        quantity: u32,
        deposit: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Body {
    /// Feet position. Y is up; X/Z are horizontal world coordinates.
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub grounded: bool,
}

impl PlayerInput {
    pub fn valid(&self) -> bool {
        self.forward.is_finite()
            && self.strafe.is_finite()
            && self.yaw.is_finite()
            && self.pitch.is_finite()
            && self.forward.abs() <= 1.0
            && self.strafe.abs() <= 1.0
            && self.yaw.abs() <= std::f32::consts::TAU
            && self.pitch.abs() <= 1.5
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Actor3d {
    pub id: u32,
    pub kind: u8,
    pub position: [f32; 3],
    pub yaw: f32,
    pub hp: i32,
    pub max_hp: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RemainsView {
    pub id: u64,
    /// Display position only. A submerged bag is marked at the water surface.
    pub position: [f32; 3],
    pub stacks: u8,
    pub reachable: bool,
}

/// Discriminants also index the fixed, owner-only wound array.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum BodyPart {
    Head,
    Torso,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
}

impl BodyPart {
    pub const ALL: [Self; 6] = [
        Self::Head,
        Self::Torso,
        Self::LeftArm,
        Self::RightArm,
        Self::LeftLeg,
        Self::RightLeg,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wound {
    pub damage: u8,
    pub bleeding: u8,
    pub bandaged: bool,
}

pub const DRESSING_TICKS: u8 = 90;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DressingView {
    pub action_id: u64,
    pub part: BodyPart,
    pub remaining: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NeedsView {
    pub wounds: [Wound; 6],
    pub dressing: Option<DressingView>,
    pub thermal: ThermalView,
    pub fatigue: u16,
    pub melee_ticks: u8,
    pub rest: Option<RestView>,
    pub food: u16,
    pub water: u16,
    pub damage_in: u16,
    pub near_spawn: bool,
    pub claim_in: u16,
    pub forage_in: u16,
    pub request_id: u64,
    pub feedback: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shelter {
    #[default]
    Surveying,
    Open,
    Covered,
    Enclosed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cold {
    #[default]
    Normal,
    Chilly,
    Hypothermia,
    Severe,
}

/// Owner only. Degrees and the last one-second change are in hundredths of °C.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThermalView {
    pub temperature: u16,
    pub change: i8,
    pub cold: Cold,
    pub shelter: Shelter,
    pub snow: bool,
    pub high: bool,
    pub night: bool,
    pub active: bool,
    pub damage_in: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RestView {
    pub action_id: u64,
    pub remaining_seconds: u16,
    pub healing_blocked: bool,
    pub heal_in: u16,
}

/// Only the owner sees the first fatal event. Older worlds recorded no cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeathCause {
    Unknown,
    Combat,
    BloodLoss,
    Dehydration,
    Starvation,
    Hypothermia,
    OutOfWorld,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurvivalSnapshot {
    /// Only for the receiving profile, never part of a public actor.
    pub craft: Option<crate::CraftView>,
    pub utility: Option<crate::UtilityResult>,
    pub death_cause: Option<DeathCause>,
    pub life: CharacterLife,
    pub needs: NeedsView,
    pub remains: Vec<RemainsView>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot3d {
    pub survival: Option<Box<SurvivalSnapshot>>,
    pub seq: u32,
    pub body: Body,
    pub flying: bool,
    pub actors: Vec<Actor3d>,
    pub items: Vec<GroundItem3d>,
    pub hp: i32,
    pub inventory: crate::PlayerInventory,
    pub log: Vec<crate::LogEntry>,
    pub container: Option<Box<ContainerSnapshot>>,
    pub container_error: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn owner_death_roundtrip() {
        use DeathCause::*;
        for cause in [
            Unknown,
            Combat,
            BloodLoss,
            Dehydration,
            Starvation,
            Hypothermia,
            OutOfWorld,
        ] {
            let snapshot = SurvivalSnapshot {
                utility: None,
                craft: Some(crate::CraftView {
                    progression: crate::Progression::new(7).unwrap(),
                    active: None,
                    request_id: 0,
                    result: None,
                }),
                life: CharacterLife {
                    generation: 7,
                    died_at: Some(Default::default()),
                },
                death_cause: Some(cause),
                needs: Default::default(),
                remains: vec![],
            };
            let bytes = rmp_serde::to_vec(&snapshot).unwrap();
            assert_eq!(
                rmp_serde::from_slice::<SurvivalSnapshot>(&bytes).unwrap(),
                snapshot
            );
        }
    }

    #[test]
    fn three_dimensional_messages_roundtrip() {
        let input = crate::ClientMessage::Input3d {
            generation: 0,
            seq: 12,
            input: PlayerInput {
                forward: 0.75,
                strafe: -0.25,
                yaw: 1.2,
                pitch: 0.3,
                jump: true,
                descend: true,
                sprint: true,
                attack: true,
                pickup: false,
            },
        };
        let bytes = rmp_serde::to_vec(&input).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<crate::ClientMessage>(&bytes).unwrap(),
            input
        );
        let snapshot = Snapshot3d {
            survival: None,
            seq: 11,
            flying: true,
            body: Body {
                position: [2.25, 9.125, 14.5],
                velocity: [0.5, -4.0, 1.0],
                grounded: false,
            },
            actors: vec![Actor3d {
                id: 1,
                kind: 0,
                position: [2.25, 9.125, 14.5],
                yaw: 1.2,
                hp: 90,
                max_hp: 100,
            }],
            items: vec![],
            hp: 90,
            inventory: crate::PlayerInventory::default(),
            log: vec![],
            container: None,
            container_error: String::new(),
        };
        let snapshot =
            crate::ServerMessage::World3d(Box::new(crate::frontier::world::WorldFrame {
                snapshot,
                frontier: crate::frontier::frame::FrontierSnapshot {
                    tick: 42,
                    clock: Default::default(),
                    scene: Default::default(),
                    notices: crate::frontier::notices::Notices::new(vec![]).unwrap(),
                    private: None,
                },
                ground: crate::frontier::ground::GroundUpdate::Inline,
            }));
        let bytes = rmp_serde::to_vec(&snapshot).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<crate::ServerMessage>(&bytes).unwrap(),
            snapshot
        );
        let chunk = crate::ServerMessage::Chunk3d {
            origin: [16, 16, 32],
            blocks: vec![STONE; 4096],
        };
        let bytes = rmp_serde::to_vec(&chunk).unwrap();
        assert!(bytes.len() < 1_048_576);
        assert_eq!(
            rmp_serde::from_slice::<crate::ServerMessage>(&bytes).unwrap(),
            chunk
        );
    }
}
