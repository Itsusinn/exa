//! Shared gameplay facts and constraints, independent of messages and simulation.
pub mod block;
mod column;
pub mod community;
mod distillation;
pub mod equipment;
pub mod furniture;
pub mod geometry;
pub mod inventory;
pub mod item;
pub mod palette;
pub mod player;
pub mod population;
pub mod progression;
pub mod recipe;
pub mod relief;
pub mod time;
pub mod utility;
pub mod vehicle;
pub use column::*;
pub use distillation::*;
pub use equipment::*;
pub use inventory::{InventoryEntry, PlayerInventory, HOTBAR_SLOTS, INVENTORY_SLOTS};

/* Share world bounds with the isolated geometry entry.
 * Origin Rust: pub const WORLD_HEIGHT: i32 = 128;
 * /// Conservative f32 physics/rendering precision limit.
 * pub const WORLD_LIMIT: i32 = 32_768;
 */
mod bounds;
pub use bounds::*;

/// Legacy spawn area's dimensions; not the streaming world's horizontal bounds.
pub const WORLD_SIZE: [i32; 3] = [64, 32, 64];
pub const SECTIONS_PER_COLUMN: usize = (WORLD_HEIGHT / CHUNK_EDGE) as usize;
pub const CONTAINER_REACH: f32 = 3.5;
pub const BLOCK_REACH: f32 = 4.5;

pub fn valid_position(p: [f32; 3]) -> bool {
    p.iter().all(|v| v.is_finite()) && valid_voxel(p.map(|v| v.floor() as i32))
}

pub fn column_at(p: [f32; 3]) -> [i32; 2] {
    [p[0], p[2]].map(|v| (v / CHUNK_EDGE as f32).floor() as i32)
}

pub fn valid_voxel(p: [i32; 3]) -> bool {
    (-WORLD_LIMIT..WORLD_LIMIT).contains(&p[0])
        && (0..WORLD_HEIGHT).contains(&p[1])
        && (-WORLD_LIMIT..WORLD_LIMIT).contains(&p[2])
}
