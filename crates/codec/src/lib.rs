//! Binary formats shared by exa production code and the Vest verifier.
#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]

pub mod archive;
pub mod distant;
pub mod frame;

// Keep the actual terrain callers in the same proof as the Vest predicate.
#[cfg(verus_keep_ghost)]
extern crate self as exa_codec;
#[cfg(verus_keep_ghost)]
extern crate self as exa_model;
#[cfg(verus_keep_ghost)]
extern crate self as exa_protocol;
#[cfg(verus_keep_ghost)]
#[path = "../../../verification/terrain.rs"]
mod terrain;
#[cfg(verus_keep_ghost)]
pub use terrain::*;

// Verify the archive with the shared palette kernel, without a native dependency cycle.
#[cfg(verus_keep_ghost)]
extern crate self as exa_simulation;
#[cfg(verus_keep_ghost)]
#[path = "../../../verification/sections.rs"]
mod sections;
#[cfg(verus_keep_ghost)]
pub use sections::palette;
