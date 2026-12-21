//! Common launcher and process binding for v2 traces.
use crate::comparison::records::{fields, number, parse};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{fs, path::Path};

// The shared duplicate-key check normalizes integral floats for graphics.
// Preserve integer vs float everywhere else, especially FILETIME and PDH.
pub fn strict(path: &Path) -> Result<Value> {
    let text = fs::read_to_string(path)?;
    let normalized = parse(&text).with_context(|| path.display().to_string())?;
    let mut raw: Value = serde_json::from_str(&text)?;
    if path.ends_with("result.json") && raw.get("graphics").is_some() {
        raw["graphics"] = normalized["graphics"].clone();
    }
    Ok(raw)
}

pub fn sampling(s: &Value, a: &Value, run: &Value, godot: bool) -> Result<Value> {
    fields(
        s,
        &json!({"version":2,"available":true,"mode":a["mode"],"desktop":a["desktop"],
        "adapter":a["adapter"],"launch_record":"launch.json","launcher_pid":a["pid"],
        "window_pid":a["window_pid"],"window_exit":0,"fingerprint":run["fingerprint"],
        "geometry_sha256":run["geometry_sha256"]}),
    )?;
    let exe = a["command"][0]
        .as_str()
        .context("exe")?
        .to_ascii_lowercase();
    let image = s["image"]
        .as_str()
        .context("image")?
        .trim_start_matches(r"\\?\")
        .to_ascii_lowercase();
    ensure!(
        image
            == if godot {
                format!(
                    "{}.exe",
                    exe.strip_suffix("_console.exe").context("console")?
                )
            } else {
                exe
            },
        "sample image"
    );
    let created = number(&s["window_process"], "created_filetime_100ns")?;
    ensure!(
        created > 0
            && s["window_process"]["pid"] == a["window_pid"]
            && s["early_process"] == s["window_process"],
        "early/window identity"
    );
    let trace = &s["trace"];
    let times = &trace["final_times"];
    ensure!(
        number(times, "created_filetime_100ns")? == created
            && number(times, "exited_filetime_100ns")? > created,
        "final process times"
    );
    let samples = trace["samples"].as_array().context("samples")?;
    ensure!(!samples.is_empty(), "empty samples");
    for (i, sample) in samples.iter().enumerate() {
        ensure!(
            number(sample, "index")? == i as u64
                && number(&sample["times"], "created_filetime_100ns")? == created,
            "sample identity"
        );
    }
    fields(
        &s["summary"],
        &json!({"available":true,"count":samples.len()}),
    )?;
    Ok(
        json!({"version":2,"samples":samples.len(),"window_process":s["window_process"],"aligned":false}),
    )
}
