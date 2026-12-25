//! Native exa UI. The host owns egui context, platform output, Controller and settings file.
pub mod build;
pub mod crafting;
pub mod design;
pub mod frontier;
pub mod hud;
mod icons;
pub mod inspection;
pub mod inventory;
pub mod menu;
#[cfg(feature = "gpu")]
pub mod painter;
#[cfg(test)]
mod pair;
pub mod theme;
pub mod utility;
pub mod world_text;

pub use egui;
pub use menu::{Action, Menu, Output};
