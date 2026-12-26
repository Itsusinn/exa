//! Validate offline recordings and play back their camera tracks and world events.

mod playback;
mod recording;

pub use exa_protocol::{
    distant_plan, GameMode, CHUNK_EDGE, FAR_DISTANCE, FAR_FINE_RADIUS, PROTOCOL_VERSION,
    SECTIONS_PER_COLUMN, TICKS_PER_SECOND, VIEW_RADIUS,
};
// Keep the existing paths for offline hosts and their checkpoint types.
pub use exa_terrain_display::{coverage, Coverage};
pub use playback::*;
pub use recording::*;
