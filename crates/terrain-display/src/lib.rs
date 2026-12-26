//! Terrain selection and mesh handoff for the native client.

pub mod coverage;

/// Ordered readiness levels for the current terrain view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Coverage {
    Near,
    Guard,
    Full,
}
