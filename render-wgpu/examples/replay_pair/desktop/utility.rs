//! Audit single-player power and water from a single-use fixture in this run's directory.
use super::{audit, records, sha256, ADAPTER};
use anyhow::{ensure, Context, Result};
use records::number;
use serde_json::{json, Value};
use std::path::Path;

#[path = "utility/archive.rs"]
pub(super) mod archive;
#[path = "utility/authority.rs"]
mod authority;
#[cfg(test)]
#[path = "utility/captured.rs"]
mod captured;
#[path = "utility/disk.rs"]
pub(super) mod disk;
#[path = "utility/evidence.rs"]
mod evidence;
#[path = "utility/fixture.rs"]
pub(super) mod fixture;
#[path = "utility/frame.rs"]
mod frame;
#[path = "utility/input.rs"]
mod input;
#[path = "utility/ledger.rs"]
mod ledger;
#[path = "utility/panel.rs"]
mod panel;
#[path = "utility/pixels.rs"]
mod pixels;
#[path = "utility/route.rs"]
mod route;
#[path = "utility/stream.rs"]
mod stream;
#[cfg(test)]
#[path = "utility/tests.rs"]
mod tests;

pub(super) use fixture::claim;
pub(super) const PROFILE: &str = "exa-native-utility-v1";
const SIZE: [u32; 2] = [1280, 800];
pub(super) const SHOTS: [&str; 12] = [
    "hud.png",
    "fuel.png",
    "loaded.png",
    "shortage.png",
    "rejected.png",
    "produced.png",
    "claimed.png",
    "discard.png",
    "drain.png",
    "details.png",
    "reopen.png",
    "reserve.png",
];

pub(super) fn validate_id(id: &str) -> Result<()> {
    archive::uuid(id).map(drop)
}

pub(super) fn verify(dir: &Path, origin: &fixture::Origin, report: &mut Value) -> Result<()> {
    let disk = disk::verify(dir, origin)?;
    let mut summary = evidence::timeline(dir, report, route::timeline)?;
    ensure!(number(&disk, "manifest_bytes")? == number(&summary["stops"][1], "manifest_bytes")?);
    ensure!(disk["locks_released"] == true && disk["version"] == 29);
    evidence::images(dir, report, &mut summary, pixels::check)?;
    summary["disk"] = disk;
    report["audit"] = summary;
    Ok(())
}
