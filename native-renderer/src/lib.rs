//! Real-time terrain and ground item projection. The window handles submission and presentation.
pub mod actors;
mod camera;
pub mod components;
pub mod facility;
pub mod fittings;
pub mod ground;
pub mod machinery;
pub mod miniatures;
mod packet;
mod terrain;

#[cfg(feature = "gpu")]
pub mod gpu;
#[cfg(feature = "gpu")]
pub mod landscape;
#[cfg(feature = "gpu")]
pub mod materials;

pub use camera::{Bounds, Projection, NEAR};
pub use packet::Packed;
pub use terrain::{Surface, Terrain};
