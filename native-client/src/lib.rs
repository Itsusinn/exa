//! 正式原生客户端的运行核心。窗口拥有 Host，网络与权威世界仍由 Session 管理。
mod host;
pub mod input;
pub mod settings;

pub use host::{Command, CommandError, Destination, Flow, Frame, Host, Scope};
