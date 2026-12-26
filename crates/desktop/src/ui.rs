//! Window, Controller and native menus share one event dispatch, draw and presentation.
#[cfg(feature = "mcp")]
mod automation;
mod bridge;
mod composition;
mod input;
mod platform;
mod session;
#[cfg(test)]
mod tests;
mod world;

#[cfg(feature = "mcp")]
pub(crate) use automation::UiAction;
pub(crate) use composition::Overlay;
pub(crate) use session::Status;
