//! 正式原生客户端的运行核心。窗口持有 Controller，网络与权威世界仍由 Session 管理。
pub mod audio;
pub mod controller;
pub mod frontier;
mod host;
pub mod input;
pub mod settings;
pub mod terrain;
pub mod weather;

pub use controller::Controller;
pub use host::{
    crafting, design, industry, inspection, inventory, utility, Command, CommandError, Destination,
    Flow, Frame, Host, Scope,
};
