//! Native client runtime. The window owns Controller while Session manages networking and authoritative worlds.
pub mod audio;
pub mod controller;
pub mod frontier;
mod host;
#[cfg(test)]
#[path = "../../../tests/support/host_dir.rs"]
mod host_dir;
pub mod input;
pub mod render;
pub mod settings;
pub mod terrain;
pub mod weather;

pub use controller::Controller;
pub use exa_client::presentation::{item_category, item_name};
pub use exa_protocol::GameMode;
pub use host::{
    crafting, design, industry, inspection, inventory, utility, Command, CommandError, Destination,
    Flow, Frame, Host, Scope,
};
