//! Terrain coverage is shared by live clients and offline replay.
//! Recording validation and playback do not own the renderer or its clock.

pub mod coverage;
mod playback;
mod recording;

pub use exa_protocol::{
    distant_plan, GameMode, CHUNK_EDGE, FAR_DISTANCE, FAR_FINE_RADIUS, PROTOCOL_VERSION,
    SECTIONS_PER_COLUMN, TICKS_PER_SECOND, VIEW_RADIUS,
};
pub use playback::*;
pub use recording::*;
use serde::{Deserialize, Serialize};

/// Ordered readiness levels for live terrain reports and playback checkpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    Near,
    Guard,
    Full,
}
