//! Replay the same transcript checks on every platform with no file or window dependency.
use super::{
    gesture,
    records::{self, number},
    ADAPTER,
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[path = "input.rs"]
mod input;
#[path = "state.rs"]
mod state;
use input::Plan;

pub(crate) const PROFILE: &str = "exa-native-aid-v1";
pub(crate) const SHOTS: [&str; 9] = [
    "alive.png",
    "injury.png",
    "triage.png",
    "cancelled.png",
    "interrupted.png",
    "progress.png",
    "wrapped.png",
    "rested.png",
    "reopened.png",
];
const STAGES: [&str; 9] = [
    "Alive",
    "Injury",
    "Aid(Triage)",
    "Aid(Cancel)",
    "Aid(Interrupted)",
    "Aid(Progress)",
    "Aid(Wrapped)",
    "Aid(Rested)",
    "Aid(Verify)",
];
const LABELS: [&[&str]; 9] = [
    &["hp"],
    &["hp", "bleeding"],
    &["body", "cut", "two", "treat"],
    &["body", "cancelled", "cut", "two"],
    &["body", "interrupted", "cut", "two"],
    &["body", "progress", "cancel", "cut"],
    &["body", "wrapped", "treated", "one", "rest"],
    &["body", "rested", "healed", "one"],
    &["body", "healed", "one", "rest"],
];

fn photo(r: &Value, i: usize) -> Result<()> {
    records::fields(
        r,
        &json!({"stage":STAGES[i],"near":392,"pending":0,"columns":49,
        "flow":"World","ready":true,"connected":true,"running":true,"shutdown":false,
        "capture":if i<2 {"Captured"} else {"Free"}}),
    )?;
    ensure!(number(r, "solid")? > 0 && (number(r, "hand")? == 0) == (i >= 2));
    let a = &r["authority"];
    let c = &a["care"];
    let layout = &r["layout"];
    ensure!(layout["editing"] == false && layout["panel"] == if i < 2 { "None" } else { "Body" });
    for label in LABELS[i] {
        gesture::target(layout, label)?;
    }
    ensure!(
        c["request"] == [0, 0, 0, 2, 3, 4, 4, 6, 0][i]
            && c["damage"] == [0, 16, 16, 16, 16, 16, 16, 12, 12][i]
            && c["bandaged"] == (i >= 6)
            && c["rest"].is_null()
    );
    if i >= 2 {
        ensure!(c["near_spawn"] == true && a["grounded"] == true);
    }
    if i == 5 {
        ensure!(c["dressing"][1]
            .as_u64()
            .is_some_and(|n| (1..=75).contains(&n)));
    } else {
        ensure!(c["dressing"].is_null());
    }
    if i == 8 {
        ensure!(layout["boxes"]["rested"].is_null());
    }
    Ok(())
}

pub(super) fn body_pixels(i: usize, rgba: &[u8], boxes: &Value) -> Result<()> {
    ensure!((2..SHOTS.len()).contains(&i) && rgba.len() == 1280 * 800 * 4);
    for &label in LABELS[i] {
        let [x, y, u, v]: [f64; 4] = serde_json::from_value(boxes[label].clone())?;
        ensure!(x >= 0. && y >= 0. && x < u && y < v && u <= 1280. && v <= 800.);
        let mut dark = 0;
        let mut ink = 0;
        for row in y as usize..v.ceil() as usize {
            for col in x as usize..u.ceil() as usize {
                let start = (row * 1280 + col) * 4;
                let [r, g, b] = [rgba[start], rgba[start + 1], rgba[start + 2]];
                dark += usize::from(r.max(g).max(b) < 90);
                ink += usize::from(match label {
                    "cut" => r > 180 && r > g.saturating_add(50) && g > b,
                    "wrapped" | "healed" | "rested" | "treated" | "interrupted" | "cancelled"
                    | "treat" | "cancel" => r > 168 && g > 116 && r > b.saturating_add(64) && r > g,
                    _ => r.min(g).min(b) > 148,
                });
            }
        }
        ensure!(
            dark >= 30 && ink >= 45,
            "Missing panel contrast for {label}"
        );
    }
    Ok(())
}

pub(super) fn timeline(events: &[u8], result: &Value, report: &Value) -> Result<Value> {
    let pid = number(report, "pid")?;
    let desktop = &report["desktop"];
    ensure!(
        (1..=u32::MAX as u64).contains(&pid)
            && desktop
                .as_str()
                .and_then(|s| s.strip_prefix("exa-r10-"))
                .is_some_and(|s| s.len() == 32
                    && s.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
    );
    records::fields(
        report,
        &json!({"window_pid":pid,"exit":0,"window_exit":0,"timeout_seconds":240,
            "timeout":false,"host":"wgpu","mode":"native-aid","profile":PROFILE,"adapter":ADAPTER}),
    )?;
    ensure!(events.len() <= 64 << 20 && events.ends_with(b"\n"));
    let mut frames = 0;
    let mut clock = 0;
    let mut phase = 0;
    let mut previous = Value::Null;
    let mut plan = Plan::default();
    let mut shots = Vec::new();
    let mut stops = 0;
    let mut session = None;
    let mut restored = None;
    let mut last_tick = 0;
    let mut last_manifest = 0;
    let mut shutting_down = false;
    let mut started = false;
    let mut reads = BTreeSet::new();
    let mut gpu = Value::Null;
    for line in std::str::from_utf8(events)?.split_terminator('\n') {
        ensure!(line.len() <= 8192 && phase < 3);
        let mut event = records::parse(line)?;
        let us = number(&event, "us")?;
        ensure!((clock..210_000_000).contains(&us));
        clock = us;
        let row = event["data"].take();
        ensure!(event.as_object().is_some_and(|e| e.len() == 2));
        let fields = row.as_object().context("Not an event")?;
        if fields.len() == 1
            && (row["os_focus"].is_boolean()
                || row["os_dpi"].is_number()
                || row["os_size"].is_array())
        {
            continue;
        }
        match phase {
            0 => {
                ensure!(row == json!({"pid":pid,"input":"virtual","desktop":desktop}));
                phase = 1;
            }
            1 => {
                records::fields(
                    &row,
                    &json!({"adapter":ADAPTER,"kind":"DiscreteGpu","backend":"Vulkan"}),
                )?;
                gpu = row;
                phase = 2;
            }
            _ if fields.contains_key("batch") => {
                plan.input(&row, &previous, shots.len())
                    .with_context(|| format!("Input following {frames}"))?;
            }
            _ if fields.contains_key("present") => {
                frames += 1;
                ensure!(
                    row["dpi"] == 1.25
                        && row["present"] == frames
                        && row["size"] == json!([1280, 800])
                );
                plan.frame(&row, stops == 1)
                    .with_context(|| format!("Frame {frames}"))?;
                match row["action"].as_str() {
                    Some("Survival") => {
                        ensure!(!started && !shutting_down && stops < 2);
                        started = true;
                    }
                    Some("Disconnect") => {
                        ensure!(started && !shutting_down && row["flow"] == "World");
                        shutting_down = true;
                    }
                    Some("Exit") => ensure!(stops == 2 && !started && row["flow"] == "Home"),
                    _ => {}
                }
                let a = &row["authority"];
                if row["flow"] == "World" {
                    ensure!(started);
                    let src = (
                        number(&row, "generation")?,
                        number(&row, "source")?,
                        number(a, "player")?,
                    );
                    ensure!(
                        src.1 > 0
                            && src.2 > 0
                            && row["connected"] == true
                            && row["running"] == true
                    );
                    if stops == 0 {
                        ensure!(session.get_or_insert(src) == &src && a["life"] == 1);
                    } else {
                        let old = session.context("Missing first source")?;
                        ensure!(
                            stops == 1
                                && src.0 > old.0
                                && src.1 != old.1
                                && restored.get_or_insert(src) == &src
                        );
                    }
                    let tick = number(a, "tick")?;
                    ensure!(tick >= last_tick);
                    last_tick = tick;
                    ensure!(row["bags"] == 0);
                } else {
                    ensure!(a.is_null() && row["bags"] == 0 && row["hand"] == 0);
                }
                if row.get("manifest_bytes").is_some() {
                    ensure!(
                        row["stage"] == "Stop"
                            && row["flow"] == "Home"
                            && number(&row, "manifest_bytes")? > 8
                            && row["running"] == false
                            && row["connected"] == false
                            && row["shutdown"] == false
                    );
                    ensure!(stops < 2 && shots.len() == 8 + stops);
                    ensure!(started && shutting_down);
                    started = false;
                    shutting_down = false;
                    last_manifest = number(&row, "manifest_bytes")?;
                    stops += 1;
                    last_tick = 0;
                }
                if let Some(name) = row["png"].as_str() {
                    let index = shots.len();
                    ensure!(
                        SHOTS.get(index) == Some(&name)
                            && previous["png"].is_null()
                            && previous["source"] == row["source"]
                            && plan.last + 1 < frames
                    );
                    photo(&previous, index).with_context(|| format!("Reservation for {name}"))?;
                    photo(&row, index).with_context(|| format!("Readback of {name}"))?;
                    let digest = row["rgba"].as_str().context("Missing digest")?;
                    ensure!(
                        digest.len() == 64
                            && digest.bytes().all(|b| b.is_ascii_hexdigit())
                            && reads.insert(digest.to_owned())
                    );
                    shots.push(json!({"file":name,"present":frames,"us":us,"source":row["source"],"authority":a,"boxes":row["layout"]["boxes"],"rgba":digest}));
                } else {
                    ensure!(
                        row.get("png") == Some(&Value::Null)
                            && row.get("rgba") == Some(&Value::Null)
                    );
                }
                previous = row;
            }

            _ => {
                ensure!(&row == result && previous["action"] == "Exit");
                phase = 3;
            }
        }
    }
    ensure!(phase == 3 && stops == 2 && restored.is_some() && shots.len() == SHOTS.len());
    let count = plan.finish()?;
    records::fields(
        result,
        &json!({"controller":"Exited","desktop":desktop,"passed":true,"system_input":false,
        "scanout_verified":false,"readbacks":SHOTS,"presented":frames,"batches":count,"profile":PROFILE,"stops":2}),
    )?;
    ensure!(result["manifest_bytes"] == last_manifest);
    ensure!(number(result, "elapsed_ms")? < 210000);
    Ok(
        json!({"gpu":gpu,"shots":shots,"frames":frames,"batches":count,"stops":stops,"elapsed_ms":result["elapsed_ms"]}),
    )
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
