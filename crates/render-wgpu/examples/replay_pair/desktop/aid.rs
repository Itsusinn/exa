//! Bind the two survival sessions to their saved evidence and nine captured images.
use super::{
    audit, gesture, life, records, sha256,
    world::{aid_files, read},
    ADAPTER,
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::path::Path;

#[path = "aid/review.rs"]
mod review;
use review::timeline;
pub(super) use review::{PROFILE, SHOTS};

fn check_pixels(i: usize, rgba: &[u8], boxes: &Value) -> Result<()> {
    if i < 2 {
        life::check_pixels(i, rgba, boxes)
    } else {
        review::body_pixels(i, rgba, boxes)
    }
}

fn bound(shot: &Value, digest: &str) -> Result<()> {
    ensure!(shot["rgba"] == digest, "Readback mismatch");
    Ok(())
}

pub(super) fn verify(dir: &Path, report: &mut Value) -> Result<()> {
    let disk = aid_files(dir)?;
    let out = dir.join("out");
    let events = read(&out.join("events.jsonl"), 64 << 20)?;
    let raw = read(&out.join("result.json"), 8192)?;
    let result = records::parse(std::str::from_utf8(&raw)?)?;
    ensure!(result["manifest_bytes"] == disk["manifest_bytes"]);
    let mut review = timeline(&events, &result, report)?;
    let mut hashes = json!({"events.jsonl":sha256(&events),"result.json":sha256(&raw),
        "stdout.log":sha256(&read(&dir.join("stdout.log"),16<<20)?)});
    for (i, name) in SHOTS.iter().enumerate() {
        let png = read(&out.join(name), 8 << 20)?;
        let rgba = audit::pixels(&png, [1280, 800])?;
        bound(&review["shots"][i], &sha256(&rgba))
            .with_context(|| format!("Binding for {name}"))?;
        check_pixels(i, &rgba, &review["shots"][i]["boxes"])
            .with_context(|| format!("Pixel check for {name}"))?;
        hashes[name] = json!(sha256(&png));
    }
    ensure!(result["tool_sha256"].as_str().is_some_and(|s| s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())));
    review["tool_sha256"] = result["tool_sha256"].clone();
    review["disk"] = disk;
    report["audit"] = review;
    report["sha256"] = hashes;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires native-aid window evidence"]
    fn review_captured_aid() -> Result<()> {
        use super::super::{check_build, path, tag, Mode};
        let id = std::env::var("EXA_R10_AID_ID")?;
        tag(Mode::Aid, std::slice::from_ref(&id))?;
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let dir = repo.join("target").join(format!("r10-native-{id}"));
        aid_files(&dir)?;
        let load = |p: &Path, max| records::parse(std::str::from_utf8(&read(p, max)?)?);
        let mut report = load(&dir.join("native-aid.json"), 1 << 20)?;
        let build = load(&dir.with_extension("build.json"), 1 << 20)?;
        let exe = repo.join("target").join("debug").join("exa.exe");
        ensure!(
            report["passed"] == true && report["build"] == build && report["run"] == path(&dir)?
        );
        ensure!(
            report["command"] == json!([path(&exe)?])
                && build["artifact"]["executable"] == path(&exe)?
        );
        check_build(Mode::Aid, &build, repo, &exe, &read(&exe, 512 << 20)?)?;
        let original = report.clone();
        verify(&dir, &mut report)?;
        ensure!(original == report, "Capture review changed");
        let out = dir.join("out");
        let result = load(&out.join("result.json"), 8192)?;
        let bytes = read(&out.join("events.jsonl"), 64 << 20)?;

        let events = std::str::from_utf8(&bytes)?;
        let mut swaps = 0;
        let mut rejected_by_pixels = 0;
        for (j, name) in SHOTS.iter().enumerate() {
            let rgba = audit::pixels(&read(&out.join(name), 8 << 20)?, [1280, 800])?;
            let digest = sha256(&rgba);
            for i in 0..SHOTS.len() {
                if i == j {
                    continue;
                }
                let shot = &report["audit"]["shots"][i];
                ensure!(bound(shot, &digest).is_err());
                swaps += 1;
                rejected_by_pixels += usize::from(check_pixels(i, &rgba, &shot["boxes"]).is_err());
            }
        }
        ensure!(swaps == 72);
        eprintln!("Rejected {swaps} swaps by digest, {rejected_by_pixels} by pixels alone");
        let mut n = 0;
        let mut reject = |needle: &str, pointer: &str, value: Value| -> Result<()> {
            let line = events
                .lines()
                .find(|s| s.contains(needle))
                .context("No matching event")?;
            let mut event = records::parse(line)?;
            let field = event["data"].pointer_mut(pointer).context("No field")?;
            ensure!(*field != value);
            *field = value;
            let changed = events.replacen(line, &event.to_string(), 1);
            ensure!(
                timeline(changed.as_bytes(), &result, &report).is_err(),
                "Accepted mutation of {pointer}"
            );
            n += 1;
            Ok(())
        };
        for (name, pointer, value) in [
            ("alive.png", "/authority/hp", json!(0)),
            ("injury.png", "/authority/cuts", json!(0)),
            ("triage.png", "/authority/care/bandages", json!(1)),
            ("cancelled.png", "/authority/care/dressing", json!([1, 30])),
            ("interrupted.png", "/authority/grounded", json!(false)),
            ("progress.png", "/authority/care/dressing/1", json!(89)),
            ("wrapped.png", "/authority/revision", json!(0)),
            ("rested.png", "/authority/care/damage", json!(16)),
            ("reopened.png", "/authority/care/request", json!(6)),
        ] {
            reject(&format!(r#""png":"{name}""#), pointer, value)?;
        }
        for (needle, pointer, value) in [
            (r#""virtual":"left-down""#, "/pixel/0", json!(0)),
            (r#""virtual":"left-down""#, "/ui_consumed", Value::Null),
            (r#""virtual":"left-down""#, "/handled", Value::Null),
            (r#""virtual":"spawn""#, "/text", json!("sent")),
            (r#""virtual":"key""#, "/edges", json!(["up", "down"])),
            (r#""virtual":"travel""#, "/aim/dx", json!(1e5)),
            (r#""virtual":"jump""#, "/pressed", json!(false)),
            (r#""action":"Items""#, "/action", json!("None")),
            (r#""action":"Spawn""#, "/action", json!("None")),
            (
                r#""png":"reopened.png""#,
                "/source",
                report["audit"]["shots"][0]["source"].clone(),
            ),
        ] {
            reject(needle, pointer, value)?;
        }
        eprintln!("Rejected {n} altered events");
        Ok(())
    }
}
