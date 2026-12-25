use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NeedsRequest {
    pub player_id: u32,
    pub generation: u32,
    pub request_id: u64,
    pub revision: u64,
    pub action: NeedsAction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum NeedsAction {
    StartRest,
    Bandage {
        part: crate::BodyPart,
        slot: u8,
        item_id: String,
    },
    CancelBandage {
        action_id: u64,
    },
    CancelRest {
        action_id: u64,
    },
    Use {
        slot: u8,
        item_id: String,
    },
    Claim,
    Gather {
        target: [i32; 3],
        expected: u8,
        yaw: f32,
        pitch: f32,
    },
}

// v35/v36 World3d carries a bare snapshot. Require an exact login match.
pub const PROTOCOL_VERSION: u32 = 37;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClientMessage {
    Input3d {
        generation: u32,
        seq: u32,
        input: crate::PlayerInput,
    },
    Chat3d {
        text: String,
    },
    Login {
        version: u32,
        player_name: String,
        player_uuid: [u8; 16],
    },
    Logout,
    Ping {
        seq: u32,
    },
    Needs(NeedsRequest),
    Craft(crate::CraftRequest),
    Container(u32, crate::ContainerCommand),
    Inventory(u32, crate::InventoryCommand),
    EditBlock(u32, crate::BlockEdit),
    Equipment(u32, crate::EquipmentCommand),
    Distillation(crate::DistillationCommand),
    NewCharacter {
        generation: u32,
    },
    // Independent streams. Dispatch with the authenticated connection ID.
    // Recheck ranges, current life and replay order before applying intent.
    Vehicle(crate::vehicle::VehicleRequest),
    Community(crate::community::Request),
    Tracking(crate::frontier::private::PageRequest),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ServerMessage {
    ItemCatalog(crate::ItemRegistry),
    RecipeCatalog(crate::RecipeCatalog),
    ClockSync {
        mode: crate::GameMode,
        clock: crate::WorldClock,
    },
    /// Display-only terrain, separate from the authoritative nearby voxel grid.
    DistantView {
        epoch: u64,
        center: [i32; 2],
    },
    DistantTile {
        epoch: u64,
        key: crate::DistantTileKey,
        revision: u64,
        blocks: Vec<u8>,
    },
    Distillation(crate::DistillationReply),
    PipeRouteReply(crate::PipeRouteReply),
    AssemblyReport(crate::AssemblyReport),
    UnloadColumn {
        column: [i32; 2],
    },
    Welcome3d {
        player_id: u32,
        seed: u64,
        rotation: [f32; 2],
    },
    Chunk3d {
        origin: [i32; 3],
        blocks: Vec<u8>,
    },
    /// Adopt all three parts together after session and world checks.
    World3d(Box<crate::frontier::world::WorldFrame>),
    Error {
        code: u32,
        text: String,
    },
    Pong {
        seq: u32,
    },
    EquipmentState {
        revision: u64,
        devices: Vec<crate::EquipmentSnapshot>,
    },
    /// Stage in order until World3d confirms the same recipient, tick and total.
    GroundPage(crate::frontier::ground::GroundPage),
}

// Test-only subset of the shared v35/v36 external tags. Keep the original
// snapshot layout for size comparisons and sequential capture reads.
#[cfg(test)]
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum V36Message {
    World3d(crate::Snapshot3d),
    ClockSync {
        mode: crate::GameMode,
        clock: crate::WorldClock,
    },
}

#[cfg(test)]
mod tests {
    mod v37;

    use super::*;
    use serde::de::DeserializeOwned;
    use std::fmt::Debug;

    fn roundtrip<T>(v: T)
    where
        T: Serialize + DeserializeOwned + PartialEq + Debug,
    {
        let bytes = rmp_serde::to_vec(&v).expect("serialize");
        let back: T = rmp_serde::from_slice(&bytes).expect("deserialize");
        assert_eq!(v, back);
    }

    #[test]
    fn client_session_messages() {
        assert_eq!(PROTOCOL_VERSION, 37);
        roundtrip(NeedsAction::StartRest);
        roundtrip(NeedsAction::Bandage {
            part: crate::BodyPart::LeftArm,
            slot: 8,
            item_id: crate::BANDAGE.into(),
        });
        roundtrip(NeedsAction::CancelBandage { action_id: 3 });
        roundtrip(NeedsAction::CancelRest { action_id: 123 });
        roundtrip(ClientMessage::Needs(NeedsRequest {
            player_id: 5,
            generation: 2,
            request_id: 4,
            revision: 3,
            action: NeedsAction::Use {
                slot: 1,
                item_id: crate::RATION.into(),
            },
        }));
        roundtrip(ClientMessage::NewCharacter { generation: 2 });
        roundtrip(ClientMessage::Login {
            version: PROTOCOL_VERSION,
            player_name: "alice".to_string(),
            player_uuid: [1; 16],
        });
        roundtrip(ClientMessage::Chat3d {
            text: "hello".to_string(),
        });
        roundtrip(ClientMessage::Logout);
        roundtrip(ClientMessage::Ping { seq: 99 });
    }

    #[test]
    fn private_thermal_readings_roundtrip() {
        roundtrip(crate::NeedsView {
            wounds: [crate::Wound {
                damage: 32,
                bleeding: 2,
                bandaged: false,
            }; 6],
            dressing: Some(crate::DressingView {
                action_id: 3,
                part: crate::BodyPart::RightLeg,
                remaining: 12,
            }),
            thermal: crate::ThermalView {
                temperature: 3298,
                change: -3,
                cold: crate::Cold::Severe,
                shelter: crate::Shelter::Open,
                high: true,
                snow: true,
                night: true,
                active: true,
                damage_in: 5,
            },
            ..Default::default()
        });
    }

    #[test]
    fn server_session_messages() {
        let mut clock = crate::WorldClock::default();
        clock.advance_tick();
        roundtrip(ServerMessage::ClockSync {
            mode: crate::GameMode::Survival,
            clock,
        });
        roundtrip(ServerMessage::Welcome3d {
            player_id: 1,
            seed: 0xDEAD_BEEF,
            rotation: [0.5, -0.1],
        });
        roundtrip(ServerMessage::Error {
            code: 1,
            text: "bad".to_string(),
        });
        roundtrip(ServerMessage::Pong { seq: 5 });
    }
}
