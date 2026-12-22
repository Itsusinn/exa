//! Audit a no-argument menu launch from the isolated Job that just exited.
use super::{audit, local, records, sha256, ADAPTER};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{fs, path::Path};

#[path = "menu/images.rs"]
mod images;
#[path = "menu/route.rs"]
mod route;
#[cfg(test)]
#[path = "menu/tests.rs"]
mod tests;

pub(super) const PROFILE: &str = "exa-native-menu-v1";
const LARGE: [u32; 2] = [1280, 800];
const SMALL: [u32; 2] = [961, 601];
const SHOTS: [&str; 6] = [
    "home.png",
    "river.png",
    "single.png",
    "multiplayer.png",
    "settings.png",
    "small.png",
];

// The first launch only changes automatic scaling to 100%. Check unchanged defaults and duplicates.
const SETTINGS: &str = r#"[audio]
ui_sound=true
world_volume=70.0
world_muted=false

[input]
sensitivity=1.0

[interface]
scale_percent=100
motion=true

[video]
fov=72.0
fullscreen=false
quality="high"
antialiasing="msaa4"
gi=true
shadow=2
particles=2
"#;

pub(super) fn inventory(dir: &Path, files: &[&str]) -> Result<()> {
    local(dir)?;
    crate::comparison::inventory(dir, &files.iter().map(|s| s.to_string()).collect())?;
    for file in files {
        local(&dir.join(file))?;
    }
    Ok(())
}

// AMD can create two caches under isolated HOME. Reject reparse points and unexpected entries at every level.
pub(super) fn user_files(dir: &Path, level: usize) -> Result<()> {
    local(dir)?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        local(&path)?;
        let name = entry.file_name();
        let name = name.to_str().context("invalid user file name")?;
        match (level, name) {
            (0, "settings.cfg") if entry.file_type()?.is_file() => {}
            (0, ".cache") | (1, "AMD") | (2, "DxcCache" | "VkCache") => {
                user_files(&path, level + 1)?;
            }
            (3, _) if entry.file_type()?.is_file() => {
                let stem = name
                    .strip_suffix(".parc")
                    .context("unknown driver cache file")?;
                ensure!(
                    !stem.is_empty() && stem.bytes().all(|c| c.is_ascii_hexdigit() || c == b'.')
                );
            }
            _ => anyhow::bail!("unexpected user file {}", path.display()),
        }
    }
    Ok(())
}

fn settings(user: &Path) -> Result<Value> {
    user_files(user, 0)?;
    let bytes = fs::read(user.join("settings.cfg"))?;
    ensure!(
        bytes == SETTINGS.as_bytes(),
        "unexpected first saved settings"
    );
    Ok(json!(sha256(&bytes)))
}

pub(super) fn offline_files(dir: &Path, report_name: &str) -> Result<()> {
    local(dir)?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        local(&entry.path())?;
        match entry.file_name().to_str() {
            Some("out" | "user") if entry.file_type()?.is_dir() => {}
            Some(name)
                if (matches!(name, "stdout.log" | "exit.txt") || name == report_name)
                    && entry.file_type()?.is_file() => {}
            _ => anyhow::bail!("unexpected run file {}", entry.path().display()),
        }
    }
    ensure!(
        fs::read(dir.join("exit.txt"))? == b"0\n",
        "exit code mismatch"
    );
    Ok(())
}
pub(super) fn verify(dir: &Path, report: &mut Value) -> Result<()> {
    offline_files(dir, "native-menu.json")?;
    let out = dir.join("out");
    let mut files = vec!["events.jsonl", "result.json"];
    files.extend(SHOTS);
    inventory(&out, &files)?;
    let log = fs::read_to_string(out.join("events.jsonl"))?;
    let result = fs::read_to_string(out.join("result.json"))?;
    let mut hashes = json!({
        "events.jsonl":sha256(log.as_bytes()),"result.json":sha256(result.as_bytes()),
        "stdout.log":sha256(&fs::read(dir.join("stdout.log"))?),
        "user/settings.cfg":settings(&dir.join("user"))?,
    });
    let rows = log
        .lines()
        .map(records::parse)
        .collect::<Result<Vec<_>>>()?;
    let mut audit = route::timeline(&rows, &records::parse(&result)?, report)?;
    let mut home = Vec::new();
    for (i, name) in SHOTS.into_iter().enumerate() {
        let bytes = fs::read(out.join(name))?;
        hashes[name] = json!(sha256(&bytes));
        let size = if i == 5 { SMALL } else { LARGE };
        let rgba = audit::pixels(&bytes, size).with_context(|| format!("read {name}"))?;
        audit["controls"][name] = images::controls(&rgba, size, name)
            .with_context(|| format!("check menu region {name}"))?;
        if i == 0 {
            home = rgba;
        } else if i == 1 {
            audit["motion"] = images::motion(&home, &rgba)?;
        }
    }
    report["audit"] = audit;
    report["sha256"] = hashes;
    Ok(())
}
