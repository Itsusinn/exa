//! Shared file and archive checks for package and paired window runs.
use anyhow::{ensure, Context, Result};
use std::path::Path;
#[path = "storage/archive.rs"]
pub(super) mod archive;
#[path = "storage/disk.rs"]
pub(super) mod disk;
#[path = "storage/fixture.rs"]
pub(super) mod fixture;
pub(super) fn validate_id(id: &str) -> Result<()> {
    archive::uuid(id).map(drop)
}
