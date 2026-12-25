//! Thermodynamics, steady-state design and conservative equipment steps.
//! Inputs and outputs are plain Rust values. Scheduling, persistence and all
//! decisions to commit a proposal belong to the calling authority.
pub mod distillation;
pub mod power;
pub mod process;
pub mod thermo;
