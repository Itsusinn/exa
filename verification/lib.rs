//! Verus entry point. Compile the same implementations that Cargo builds.
// Only Verus expands the loop attributes in the production source.
#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]

extern crate self as exa_model;
extern crate self as exa_protocol;
extern crate self as exa_simulation;

#[path = "../model/src/item/instance.rs"]
pub mod item;
#[path = "../model/src/time.rs"]
pub mod time;
pub use item::{ItemInstance, CROWBAR};
#[path = "../protocol/src/types.rs"]
pub mod types;
pub use types::InventoryEntry;
#[path = "../protocol/src/inventory.rs"]
pub mod protocol_inventory;
pub use protocol_inventory::*;
#[path = "../simulation/src/inventory.rs"]
pub mod inventory;
pub use time::WorldClock;
#[path = "../protocol/src/voxel/ownership.rs"]
pub mod facts;
pub use facts::*;
#[path = "../server/src/chunk_data/codec.rs"]
pub mod codec;
#[path = "../protocol/src/voxel/input.rs"]
pub mod input;
#[path = "../server/src/voxel/ownership.rs"]
pub mod ownership;
#[path = "../simulation/src/palette.rs"]
pub mod palette;
#[path = "../simulation/src/grid/section.rs"]
pub mod section;
pub use input::*;
#[path = "../client-core/src/voxel/inputs.rs"]
pub mod client_inputs;
#[path = "../server/src/voxel/inputs.rs"]
pub mod server_inputs;

// V6 operates on the same equipment records as the native authority.
#[path = "../model/src/distillation.rs"]
pub mod distillation;
pub use distillation::{DistillationResult, DistillationSpec, DistillationStage};
#[path = "../model/src/equipment.rs"]
pub mod equipment;
pub use equipment::*;
#[path = "../server/src/voxel/industrial_commit.rs"]
pub mod industrial_commit;
#[path = "../simulation/src/pipe_route/path.rs"]
pub mod path;
#[path = "../server/src/voxel/pipe_laying/transaction.rs"]
pub mod transaction;

// V7 terrain and scheduling.
#[path = "../model/src/bounds.rs"]
pub mod bounds;
pub use bounds::*;
#[path = "../protocol/src/voxel/column.rs"]
pub mod column;
pub use column::*;
#[path = "../simulation/src/grid/coordinates.rs"]
pub mod coordinates;
#[path = "../protocol/src/distant/layout.rs"]
pub mod layout;
pub use layout::*;
#[path = "../model/src/block.rs"]
pub mod block;
#[path = "../server/src/network/checkpoint/state.rs"]
pub mod checkpoint;
#[path = "../client-core/src/distant/receive.rs"]
pub mod receive;
#[path = "../server/src/voxel/regions/sequence.rs"]
pub mod sequence;
pub use block::valid_block;
#[path = "../protocol/src/distillation.rs"]
pub mod design_reply;
#[path = "../client/src/mesh.rs"]
pub mod mesh;
#[path = "../client/src/distant/slot.rs"]
pub mod slot;
pub use design_reply::{DistillationReply, DistillationStatus};
#[path = "../server/src/network/distillation/delivery.rs"]
pub mod delivery;
