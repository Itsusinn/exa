//! V7 terrain and V10 payload verification, included only by the Vest root.
// The native dependency and the verified source must agree on the ID range.
extern crate exa_model as native_model;
const _: [(); block::BLOCK_IDS.len()] = [(); native_model::block::BLOCK_IDS.len()];

#[path = "../model/src/block.rs"]
pub mod block;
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
#[path = "../client/src/mesh.rs"]
pub mod mesh;
#[path = "../client-core/src/distant/receive.rs"]
pub mod receive;
#[path = "../client/src/distant/slot.rs"]
pub mod slot;
