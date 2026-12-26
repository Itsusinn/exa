//! Native client runtime. The window owns Controller while Session manages networking and authoritative worlds.
pub mod audio;
pub mod controller;
pub mod frontier;
mod host;
#[cfg(test)]
use exa_host_fixtures::host_dir;
pub mod input;
pub mod render;
pub mod settings;
pub mod terrain;
pub mod weather;

pub use controller::Controller;
pub use exa_client_session::presentation::{item_category, item_name};
pub use exa_protocol::GameMode;
pub use host::{
    crafting, design, industry, inspection, inventory, utility, Command, CommandError, Destination,
    Flow, Frame, Host, Scope,
};
