//! Locate the single-use F0 fixture by run number. Verify player identity separately.
use super::utility::{
    archive::{self, Phase},
    disk::{cache, chunk, lock, regions},
    fixture::{copy, create, directory, exact, pin, read},
};
use super::{audit, records, sha256, ADAPTER};
use anyhow::{ensure, Context, Result};
use records::number;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[cfg(test)]
#[path = "station/captured.rs"]
mod captured;
#[path = "station/checkpoint.rs"]
mod checkpoint;
#[path = "station/evidence.rs"]
mod evidence;
#[path = "station/frame.rs"]
mod frame;
#[path = "station/input.rs"]
mod input;
#[path = "station/ledger.rs"]
mod ledger;
#[path = "station/operation.rs"]
pub(super) mod operation;
#[path = "station/route.rs"]
mod route;
#[path = "station/stream.rs"]
mod stream;
#[path = "station/visual.rs"]
mod visual;

pub(super) use checkpoint::claim;

const SIZE: [u32; 2] = [1280, 800];

pub(super) const PROFILE: &str = "exa-native-station-v1";
pub(super) const SHOTS: [&str; 15] = [
    "toolbox.png",
    "utility_tank.png",
    "utility_generator.png",
    "utility_purifier.png",
    "preview-02.png",
    "tank-line.png",
    "preview-06.png",
    "preview-08.png",
    "preview-11.png",
    "preview-15.png",
    "wired.png",
    "front.png",
    "east.png",
    "shutdown.png",
    "reopened.png",
];

fn run(id: &str) -> Result<i64> {
    ensure!(id.len() == 32);
    let n = i64::from_str_radix(id, 16)?;
    ensure!(
        n > 0 && id == format!("{n:032x}"),
        "noncanonical station run number"
    );
    Ok(n)
}

pub(super) fn validate_id(id: &str) -> Result<()> {
    run(id).map(drop)
}

fn source(id: &str, dir: &Path) -> Result<PathBuf> {
    let n = run(id)?;
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .context("missing workspace root")?
        .join("target");
    ensure!(dir.as_os_str() == target.join(format!("r10-native-{id}")).as_os_str());
    Ok(target.join("r6-f0-validation").join(format!("run-{n}")))
}

#[test]
fn canonical_run_only() -> Result<()> {
    for n in [1, 15, 1_800_000_000_000, i64::MAX] {
        assert_eq!(run(&format!("{n:032x}"))?, n);
    }
    for id in [
        "0",
        "1",
        "00000000000000000000000000000000",
        "0000000000000000000000000000000A",
        "+0000000000000000000000000000001",
        "00000000000000008000000000000000",
        "0000000000000000000000000000001/",
    ] {
        assert!(validate_id(id).is_err());
    }
    Ok(())
}

pub(super) fn verify(dir: &Path, origin: &checkpoint::Origin, report: &mut Value) -> Result<()> {
    evidence::verify(dir, origin, report)
}
