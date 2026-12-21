//! Independently audit an industrial sandbox window using fixed paths for this run.
use super::{audit, records, sha256, world::read, ADAPTER};
use anyhow::{ensure, Context, Result};
use records::number;
use serde_json::{json, Value};
use std::path::Path;

#[path = "industry/frame.rs"]
mod frame;
#[path = "industry/input.rs"]
mod input;
#[path = "industry/ledger.rs"]
mod ledger;
#[path = "industry/pixels.rs"]
mod pixels;
#[path = "industry/route.rs"]
mod route;
#[path = "industry/stream.rs"]
mod stream;
#[cfg(test)]
#[path = "industry/tests.rs"]
mod tests;

pub(super) const PROFILE: &str = "exa-native-industry-v1";
const SIZE: [u32; 2] = [1280, 800];
pub(super) const SHOTS: [&str; 12] = [
    "hud.png",
    "spec.png",
    "blocked.png",
    "valid.png",
    "meter.png",
    "inspect.png",
    "control.png",
    "report.png",
    "applied.png",
    "pause.png",
    "settings.png",
    "reopen.png",
];

fn rect(value: &Value) -> Result<[f64; 4]> {
    let [x, y, u, v] = serde_json::from_value::<[f64; 4]>(value.clone())?;
    ensure!(0. <= x && x < u && u <= 1280. && 0. <= y && y < v && v <= 800.);
    Ok([x, y, u, v])
}

fn document(trays: u64) -> Value {
    json!({"schema":1,"design":{
        "diameter":2,"thermo_revision":"butane-pentane-pr78-cp298-r1",
        "spec":{"trays":trays,"feed_tray":3,"feed_mol_s":1,"butane_fraction":0.5,
            "feed_temperature_k":330,"pressure_pa":400000,"reflux_ratio":2,
            "distillate_fraction":0.5}
    }})
}

// Read files only after exit. Validate asynchronous save receipts separately in presentation order.
pub(super) fn saved_design(user: &Path, trays: u64) -> Result<Value> {
    let bytes = read(&user.join("column-design.json"), 65536)?;
    let doc = records::parse(std::str::from_utf8(&bytes)?)?;
    ensure!(
        doc == document(trays),
        "saved design differs from submitted parameters"
    );
    Ok(json!({"bytes":bytes.len(),"sha256":sha256(&bytes),"trays":trays}))
}

fn designs(saved: &Value, changed: &Value, imported: &Value, applied: &Value) -> Result<u64> {
    let trays = number(&saved["spec"], "trays")?;
    ensure!((2..12).contains(&trays));
    ensure!(saved == &document(trays)["design"]);
    ensure!(changed == &document(trays + 1)["design"]);
    ensure!(
        imported == saved && applied == imported,
        "design was not restored or applied"
    );
    Ok(trays)
}

pub(super) fn verify(dir: &Path, report: &mut Value) -> Result<()> {
    let disk = super::world::industry_files(dir)?;
    let out = dir.join("out");
    let events = read(&out.join("events.jsonl"), 64 << 20)?;
    let raw = read(&out.join("result.json"), 8192)?;
    let result = records::parse(std::str::from_utf8(&raw)?)?;
    ensure!(result["manifest_bytes"] == disk["manifest_bytes"]);
    report["sha256"] = json!({"events.jsonl":sha256(&events),"result.json":sha256(&raw),
        "stdout.log":sha256(&read(&dir.join("stdout.log"),16 << 20)?)});
    let mut hashes = std::collections::BTreeSet::new();
    for name in SHOTS {
        let hash = sha256(&read(&out.join(name), 8 << 20)?);
        ensure!(hashes.insert(hash.clone()), "duplicate screenshot {name}");
        report["sha256"][name] = json!(hash);
    }
    let mut review = route::timeline(&events, &result, report)?;
    review["disk"] = disk;
    for name in SHOTS {
        let png = read(&out.join(name), 8 << 20)?;
        ensure!(report["sha256"][name] == sha256(&png));
        let rgba = audit::pixels(&png, SIZE)?;
        review["pixels"][name] = pixels::check(&rgba, name, &review["shots"][name])
            .with_context(|| format!("industrial image {name}"))?;
    }
    report["audit"] = review;
    Ok(())
}
