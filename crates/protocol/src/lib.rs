pub use exa_model::furniture::*;
pub use exa_model::item::*;
pub use exa_model::time::{GameMode, WorldClock, TICKS_PER_SECOND};
pub mod community;
pub mod crafting;
pub mod distant;
pub mod distillation;
pub use crafting::*;
pub use distant::*;
pub mod equipment;
pub mod frontier;
pub use distillation::*;
pub mod inventory;
pub use equipment::*;
pub mod messages;
pub use inventory::*;
pub mod types;

pub use messages::*;
pub use types::*;
pub mod utility;
pub use utility::*;
pub mod vehicle;
pub mod voxel;
pub use voxel::*;
pub mod wire;

#[cfg(test)]
fn limited_catalog() -> ItemRegistry {
    // Login data may impose a smaller stack than the local catalog.
    let mut rows: Vec<_> = exa_item_catalog::registry()
        .unwrap()
        .iter()
        .cloned()
        .collect();
    rows.iter_mut()
        .find(|d| d.id == BANDAGE)
        .unwrap()
        .stack_limit = 2;
    ItemRegistry::try_from(rows).unwrap()
}
