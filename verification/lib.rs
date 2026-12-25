//! Verus entry point. Compile the same implementations that Cargo builds.
// Only Verus expands the loop attributes in the production source.
#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]

extern crate self as exa_model;
extern crate self as exa_protocol;
extern crate self as exa_simulation;

#[path = "../crates/model/src/item/instance.rs"]
pub mod item;
#[path = "../crates/model/src/time.rs"]
pub mod time;
pub use item::{ItemInstance, CROWBAR};
#[path = "../crates/protocol/src/types.rs"]
pub mod types;
pub use types::InventoryEntry;
#[path = "../crates/protocol/src/inventory.rs"]
pub mod protocol_inventory;
pub use protocol_inventory::*;
#[path = "../crates/simulation/src/inventory.rs"]
pub mod inventory;
pub use time::WorldClock;
#[path = "../crates/protocol/src/voxel/ownership.rs"]
pub mod facts;
pub use facts::*;
#[path = "../crates/server/src/chunk_data/codec.rs"]
pub mod codec;
#[path = "../crates/protocol/src/voxel/input.rs"]
pub mod input;
#[path = "../crates/server/src/voxel/ownership.rs"]
pub mod ownership;
#[path = "../crates/simulation/src/palette.rs"]
pub mod palette;
#[path = "../crates/simulation/src/grid/section.rs"]
pub mod section;
pub use input::*;
#[path = "../crates/client-core/src/voxel/inputs.rs"]
pub mod client_inputs;
#[path = "../crates/server/src/voxel/inputs.rs"]
pub mod server_inputs;

// V6 operates on the same equipment records as the native authority.
#[path = "../crates/model/src/distillation.rs"]
pub mod distillation;
pub use distillation::{DistillationResult, DistillationSpec, DistillationStage};
#[path = "../crates/model/src/equipment.rs"]
pub mod equipment;
pub use equipment::*;
#[path = "../crates/server/src/voxel/industrial_commit.rs"]
pub mod industrial_commit;
#[path = "../crates/simulation/src/pipe_route/path.rs"]
pub mod path;
#[path = "../crates/server/src/voxel/pipe_laying/transaction.rs"]
pub mod transaction;

// V7 scheduling. The terrain and mesh proofs run under just vest (terrain.rs).
#[path = "../crates/server/src/network/checkpoint/state.rs"]
pub mod checkpoint;
#[path = "../crates/protocol/src/distillation.rs"]
pub mod design_reply;
#[path = "../crates/server/src/voxel/regions/sequence.rs"]
pub mod sequence;
pub use design_reply::{DistillationReply, DistillationStatus};
#[path = "../crates/server/src/network/distillation/delivery.rs"]
pub mod delivery;
