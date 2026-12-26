//! Native exa UI. The host owns egui context, platform output, Controller and settings file.
mod activation;
pub mod build;
pub mod crafting;
pub mod design;
mod focus;
pub mod frontier;
#[cfg(test)]
use exa_host_fixtures::host_dir;
pub mod hud;
mod icons;
pub mod inspection;
pub mod inventory;
pub mod menu;
#[cfg(feature = "gpu")]
pub mod painter;
#[cfg(test)]
mod pair;
#[cfg(test)]
mod test_input;
pub mod theme;
pub mod utility;
mod vitals;
pub mod world_text;

pub use egui;
pub use menu::{Action, Menu, Output};
