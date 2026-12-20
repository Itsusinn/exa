//! World time, industrial facts, design constraints, vehicle assemblies, geometry
//! and survivor communities shared without game messages.
pub mod block;
pub mod community;
mod distillation;
pub mod equipment;
pub mod furniture;
pub mod geometry;
pub mod item;
pub mod progression;
pub mod recipe;
pub mod relief;
pub mod time;
pub mod utility;
pub mod vehicle;
pub use distillation::*;
pub use equipment::*;

/* Share world bounds with the isolated geometry entry.
 * Origin Rust: pub const WORLD_HEIGHT: i32 = 128;
 * /// Conservative f32 physics/rendering precision limit.
 * pub const WORLD_LIMIT: i32 = 32_768;
 */
mod bounds;
pub use bounds::*;
pub fn valid_voxel(p: [i32; 3]) -> bool {
    (-WORLD_LIMIT..WORLD_LIMIT).contains(&p[0])
        && (0..WORLD_HEIGHT).contains(&p[1])
        && (-WORLD_LIMIT..WORLD_LIMIT).contains(&p[2])
}
