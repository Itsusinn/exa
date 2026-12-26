//! V7 terrain and V10 payload verification, included only by the Vest root.
// The native dependency and the verified source must agree on the ID range.
extern crate exa_model as native_model;
const _: [(); block::BLOCK_IDS.len()] = [(); native_model::block::BLOCK_IDS.len()];

#[path = "../crates/model/src/block.rs"]
pub mod block;
#[path = "../crates/model/src/bounds.rs"]
pub mod bounds;
pub use bounds::*;
#[path = "../crates/model/src/column.rs"]
pub mod column;
pub use column::*;
#[path = "../crates/simulation/src/grid/coordinates.rs"]
pub mod coordinates;
#[path = "../crates/protocol/src/distant/layout.rs"]
pub mod layout;
pub use layout::*;
#[path = "../crates/client-session/src/mesh.rs"]
pub mod mesh;
#[path = "../crates/client-state/src/distant/receive.rs"]
pub mod receive;
#[path = "../crates/client-session/src/distant/slot.rs"]
pub mod slot;
