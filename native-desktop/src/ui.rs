//! 窗口、控制器与原生菜单共用一次事件分派、绘制和呈现。
mod bridge;
mod composition;
mod input;
mod platform;
mod session;
#[cfg(test)]
mod tests;
mod world;

pub(crate) use composition::Overlay;
pub(crate) use session::Status;
