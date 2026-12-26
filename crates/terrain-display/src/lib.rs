//! Terrain selection and mesh handoff shared by live and offline hosts.

pub mod coverage;

use serde::{Deserialize, Serialize};

/// Ordered readiness levels for live terrain reports and playback checkpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    Near,
    Guard,
    Full,
}
