use serde::{Deserialize, Serialize};

pub const CHUNK_EDGE: i32 = 16;
/// Legacy spawn area's dimensions; not the streaming world's horizontal bounds.
pub const WORLD_SIZE: [i32; 3] = [64, 32, 64];
pub use exa_model::{valid_voxel, WORLD_HEIGHT, WORLD_LIMIT};
pub const SECTIONS_PER_COLUMN: usize = (WORLD_HEIGHT / CHUNK_EDGE) as usize;
pub const MAX_LOADED_SECTIONS: usize = 49 * SECTIONS_PER_COLUMN;
/// Server inbox capacity and maximum client inputs awaiting execution acknowledgement.
/// Includes inputs still in transport so a stalled server cannot overflow its inbox.
pub const MAX_PENDING_INPUTS: usize = 16;
pub const VIEW_RADIUS: i32 = 3;
pub fn valid_position(p: [f32; 3]) -> bool {
    p.iter().all(|v| v.is_finite()) && valid_voxel(p.map(|v| v.floor() as i32))
}
pub fn column_at(p: [f32; 3]) -> [i32; 2] {
    [p[0], p[2]].map(|v| (v / CHUNK_EDGE as f32).floor() as i32)
}
pub fn valid_column(c: [i32; 2]) -> bool {
    c.iter()
        .all(|v| (-WORLD_LIMIT / CHUNK_EDGE..WORLD_LIMIT / CHUNK_EDGE).contains(v))
}
pub use exa_model::block::*;
pub const CONTAINER_SLOTS: usize = 24;
pub const CONTAINER_STACK_LIMIT: u32 = 999;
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

/// Container identity is its voxel coordinate, independent of scene/ECS IDs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContainerSnapshot {
    pub position: [i32; 3],
    pub revision: u64,
    pub items: Vec<crate::InventoryEntry>,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerInput {
    pub forward: f32,
    pub strafe: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub jump: bool,
    pub descend: bool,
    pub sprint: bool,
    pub attack: bool,
    pub pickup: bool,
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
pub struct GroundItem3d {
    pub id: u32,
    pub position: [f32; 3],
    #[serde(alias = "name")]
    pub item_id: String,
    #[serde(default)]
    pub instance: Option<crate::ItemInstance>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RemainsView {
    pub id: u64,
    /// Display position only. A submerged bag is marked at the water surface.
    pub position: [f32; 3],
    pub stacks: u8,
    pub reachable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterLife {
    pub generation: u32,
    pub died_at: Option<crate::WorldClock>,
}

impl Default for CharacterLife {
    fn default() -> Self {
        Self {
            generation: 1,
            died_at: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurvivalSnapshot {
    pub life: CharacterLife,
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
    fn three_dimensional_messages_roundtrip() {
        let input = crate::ClientMessage::Input3d {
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
        let snapshot = crate::ServerMessage::World3d(Snapshot3d {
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
        });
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
