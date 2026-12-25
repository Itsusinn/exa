//! Audit the single-player window using fixed filenames independent of recorded paths.
use super::{audit, local, records, sha256, ADAPTER};
use anyhow::{ensure, Context, Result};
use records::number;
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
};

#[path = "world/authority.rs"]
mod authority;
#[path = "world/files.rs"]
pub(super) mod files;
pub(super) use files::{aid_files, horizon_files, industry_files, life_files};
#[path = "world/images.rs"]
mod images;
#[path = "world/route.rs"]
mod route;
#[cfg(test)]
#[path = "world/tests.rs"]
mod tests;

pub(super) const PROFILE: &str = "exa-native-world-v1";
const SIZE: [u32; 2] = [1280, 800];
const SHOTS: [&str; 6] = [
    "hud.png",
    "inventory.png",
    "body.png",
    "craft.png",
    "chat.png",
    "reopen.png",
];

pub(super) fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    local(path)?;
    let file = File::open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= limit,
        "unexpected file type or size"
    );
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == meta.len(),
        "file size changed during read"
    );
    Ok(bytes)
}

fn log(text: &str) -> impl Iterator<Item = Result<Value>> + '_ {
    text.split_terminator('\n').map(|line| {
        ensure!(line.len() <= 8192, "event too long");
        records::parse(line)
    })
}

pub(super) fn verify(dir: &Path, report: &mut Value) -> Result<()> {
    files::inventory(dir)?;
    let out = dir.join("out");
    let events = read(&out.join("events.jsonl"), 64 << 20)?;
    let result = read(&out.join("result.json"), 8192)?;
    report["sha256"] = json!({
        "events.jsonl":sha256(&events), "result.json":sha256(&result),
        "stdout.log":sha256(&read(&dir.join("stdout.log"), 16 << 20)?)
    });
    // Hash originals first to preserve evidence if verification fails midway.
    for name in SHOTS {
        report["sha256"][name] = json!(sha256(&read(&out.join(name), 8 << 20)?));
    }
    ensure!(events.ends_with(b"\n"), "incomplete final event");
    let result = records::parse(std::str::from_utf8(&result)?)?;
    let disk = files::saved(&dir.join("user"))?;
    ensure!(result["manifest_bytes"] == disk["manifest_bytes"]);
    let mut review = route::timeline(log(std::str::from_utf8(&events)?), &result, report)?;
    review["disk"] = disk;
    for name in SHOTS {
        let bytes = read(&out.join(name), 8 << 20)?;
        ensure!(report["sha256"][name] == sha256(&bytes));
        let rgba = audit::pixels(&bytes, SIZE).with_context(|| format!("readback {name}"))?;
        review["pixels"][name] = images::check(&rgba, name, &review["shots"][name])
            .with_context(|| format!("image contents {name}"))?;
    }
    report["audit"] = review;
    Ok(())
}
