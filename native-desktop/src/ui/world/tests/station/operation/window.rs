//! Bind the stopped window save to an independently reviewed construction report.
use super::super::{
    archive::{plain, single},
    fixture::Hashes,
};
use super::copy::Source;
use anyhow::{ensure, Context, Result};
use ring::digest::{digest, SHA256};
use serde_json::Value;
use std::{fs::File, io::Read, path::Path};

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for b in bytes {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

fn bind(raw: &[u8], expected: &str, dir: &Path, hashes: &Hashes) -> Result<()> {
    ensure!(
        hex(digest(&SHA256, raw).as_ref()).eq_ignore_ascii_case(expected),
        "Station report digest mismatch"
    );
    let report: Value = serde_json::from_slice(raw)?;
    ensure!(
        report["passed"] == true
            && report["mode"] == "native-station"
            && report["profile"] == "exa-native-station-v1"
            && report["run"].as_str() == Some(dir.to_str().context("Invalid path")?)
            && report["timeout"] == false
            && report["exit"] == 0
            && report["window_exit"] == 0
            && report["pid"].as_u64().is_some_and(|n| n > 0)
            && report["pid"] == report["window_pid"],
        "Expected successful native station run"
    );
    let audit = &report["audit"];
    ensure!(
        audit["stops"].as_array().is_some_and(|s| s.len() == 2)
            && audit["shots"].as_object().is_some_and(|s| s.len() == 15)
            && audit["swaps"]["binding_rejected"] == 210
            && audit["swaps"]["pixel_rejected"] == 210
            && audit["swaps"]["pixel_ambiguous"]
                .as_array()
                .is_some_and(Vec::is_empty),
        "Incomplete station audit"
    );
    let disk = &audit["disk"];
    let saved = disk["sha256"].as_object().context("Missing disk hashes")?;
    ensure!(
        disk["locks_released"] == true
            && disk["identity_same"] == true
            && disk["version"] == 29
            && disk["regions"] == 4
            && hashes.len() == 13
            && saved.len() == 11
            && hashes
                .get("world3d.bin")
                .is_some_and(|h| disk["manifest_bytes"] == h.0)
    );
    for (key, (size, hash)) in hashes {
        if matches!(key.as_str(), "world3d.bin.lock" | "1.uuid.lock") {
            ensure!(*size == 0);
        } else {
            let name = Source::Window.name(key);
            ensure!(
                saved.get(name).is_some_and(|v| *v == hex(hash)),
                "Checkpoint digest mismatch"
            );
        }
    }
    Ok(())
}

pub(super) fn verify(dir: &Path, hashes: &Hashes) -> Result<File> {
    let expected = std::env::var("EXA_STATION_REPORT_SHA256")?;
    let mut file = plain(&dir.join("native-station.json"), false)?;
    single(&file)?;
    let len = file.metadata()?.len();
    ensure!(len <= 1 << 20);
    let mut raw = Vec::new();
    file.by_ref().take(len + 1).read_to_end(&mut raw)?;
    ensure!(raw.len() as u64 == len);
    bind(&raw, &expected, dir, hashes)?;
    Ok(file)
}

#[test]
fn reject_unbound_window_or_modified_checkpoint() -> Result<()> {
    use serde_json::json;
    let mut files = Hashes::from([
        ("1.uuid".into(), (36, [1; 32])),
        ("world3d.bin".into(), (800, [2; 32])),
    ]);
    for i in 0..9 {
        files.insert(format!("region-{i}"), (80, [i + 3; 32]));
    }
    let saved: Value = files
        .iter()
        .map(|(name, (_, h))| (Source::Window.name(name).to_owned(), json!(hex(h))))
        .collect();
    for key in ["1.uuid.lock", "world3d.bin.lock"] {
        files.insert(key.into(), (0, [0; 32]));
    }
    let shots: Value = (0..15)
        .map(|i| (format!("shot-{i}"), json!(true)))
        .collect();
    let report = json!({
        "run":"run", "passed":true, "profile":"exa-native-station-v1", "mode":"native-station",
        "timeout":false,"pid":123,"window_pid":123,"exit":0,"window_exit":0,
        "audit":{"stops":[{},{}],"shots":shots,"swaps":{"pixel_rejected":210,
        "binding_rejected":210,"pixel_ambiguous":[]},"disk":{"version":29,
        "identity_same":true,"regions":4,"locks_released":true,"manifest_bytes":800,"sha256":saved}}
    });
    let run = Path::new("run");
    let raw = serde_json::to_vec(&report)?;
    let expected = hex(digest(&SHA256, &raw).as_ref());
    bind(&raw, &expected, run, &files)?;
    ensure!(bind(&raw, "", run, &files).is_err());
    ensure!(bind(&raw, &expected, Path::new("other"), &files).is_err());
    for (key, value) in [
        ("/passed", json!(false)),
        ("/window_pid", json!(124)),
        ("/audit/stops", json!([{}])),
        ("/audit/swaps/pixel_rejected", json!(209)),
        ("/audit/disk/locks_released", json!(false)),
        ("/audit/disk/sha256/client.uuid", json!(hex(&[0; 32]))),
    ] {
        let mut changed = report.clone();
        *changed.pointer_mut(key).unwrap() = value;
        let raw = serde_json::to_vec(&changed)?;
        ensure!(bind(&raw, &hex(digest(&SHA256, &raw).as_ref()), run, &files).is_err());
    }
    files.remove("region-1");
    ensure!(bind(&raw, &expected, run, &files).is_err());
    Ok(())
}
