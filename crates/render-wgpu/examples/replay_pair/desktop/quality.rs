//! Cross-check the offline menu route without importing controller or renderer code.
use super::{
    audit, menu,
    records::{self, fields, number},
    sha256,
    world::read,
    ADAPTER,
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

#[cfg(test)]
#[path = "quality/tests.rs"]
mod tests;

pub(super) const PROFILE: &str = "exa-native-quality-v1";
pub(super) const SHOTS: [&str; 11] = [
    "legacy.png",
    "custom.png",
    "low.png",
    "medium.png",
    "high.png",
    "ultra.png",
    "restored.png",
    "bounce.png",
    "off.png",
    "taa.png",
    "resume.png",
];
const TIMES: [usize; 11] = [0, 44, 85, 126, 167, 208, 249, 293, 335, 376, 419];

fn frame(row: &Value, i: usize) -> Result<()> {
    let page = match i {
        1..=3 | 378..=379 => "Pause",
        4..=377 => "Settings",
        _ => "None",
    };
    let focus = match i {
        2 => "Continue",
        3 | 379 => "Settings",
        5 => "Scale",
        6 => "Fullscreen",
        7..=250 => "Preset",
        251 => "Shadow",
        252 => "Particles",
        253..=294 => "GI",
        295..=377 => "AA",
        _ => "None",
    };
    let input = match i {
        0 | 376 | 378 => Some("Escape"),
        1 => Some("ArrowDown"),
        2 => Some("Enter"),
        4 | 5 | 249..=251 | 293 => Some("Tab"),
        44 | 85 | 126 | 167 | 208 | 252 | 294 => Some("ArrowRight"),
        335 => Some("ArrowLeft"),
        _ => None,
    };
    let apply = matches!(i, 45 | 86 | 127 | 168 | 209 | 253 | 295 | 336);
    fields(
        row,
        &json!({"page":page,"focus":focus,"input":input,"apply":apply,"step":i}),
    )?;
    // Settings actions become effective on the following frame, never on the click frame.
    let (preset, aa, shadow, particles, layers, resolution) = match i {
        46..=86 => ("Low", "Fxaa", "Low", "Sparse", 2, 1024),
        87..=127 => ("Medium", "Msaa2", "Medium", "Medium", 2, 1024),
        128..=168 => ("High", "Msaa4", "High", "Full", 4, 1536),
        169..=209 => ("Ultra", "Msaa4", "Ultra", "Full", 4, 2048),
        296..=336 => ("Custom", "Off", "High", "Full", 4, 1536),
        _ => ("Custom", "Taa", "High", "Full", 4, 1536),
    };
    let age = match i {
        87..=209 => i - 86,
        254.. => i - 253,
        _ => 0,
    };
    let samples = match aa {
        "Msaa2" => 2,
        "Msaa4" => 4,
        _ => 1,
    };
    fields(
        row,
        &json!({"preset":preset,"aa":aa,"shadow":shadow,"particles":particles,"gi":age>0}),
    )?;
    let p = &row["pipeline"];
    fields(
        p,
        &json!({"frame":age,"active":age>0,"samples":samples,"layers":layers,"resolution":resolution,
        "contacts":true,"reflections":true,"fxaa":aa=="Fxaa","taa":aa=="Taa"}),
    )?;
    let history = p["history"].as_bool().context("Missing history status")?;
    let caster: [usize; 4] = serde_json::from_value(p["casters"].clone())?;
    ensure!(caster[..layers].iter().all(|&n| n > 0) && caster[layers..].iter().all(|&n| n == 0));
    let weight = age.saturating_sub(1).min(36) as f32 / 36.;
    records::float(p, "blend", 1. - (1. - weight).powi(2))?;
    let uploads = number(p, "uploads")?;
    ensure!(if age == 1 {
        (1..=128).contains(&uploads)
    } else {
        uploads == 0
    });
    if aa != "Taa" || matches!(i, 210 | 337) {
        ensure!(!history);
    }
    if let Some(index) = TIMES.iter().position(|&v| i == v) {
        ensure!(history == (aa == "Taa"));
        ensure!(
            row["png"] == SHOTS[index]
                && row["rgba_sha256"].as_str().is_some_and(|s| s.len() == 64)
        );
    } else {
        fields(row, &json!({"png":null,"rgba_sha256":null}))?;
    }
    Ok(())
}

fn timeline(rows: &[Value], result: &Value, report: &Value) -> Result<Vec<String>> {
    let pid = number(report, "pid")?;
    ensure!((1..=u32::MAX as u64).contains(&pid));
    fields(
        report,
        &json!({"profile":PROFILE,"mode":"native-quality","host":"wgpu","adapter":ADAPTER,
        "window_pid":pid,"exit":0,"window_exit":0,"timeout":false}),
    )?;
    let desk = report["desktop"].as_str().context("Missing desktop")?;
    let mut last = 0;
    let mut events = Vec::new();
    for row in rows {
        let us = number(row, "us")?;
        ensure!((last..90_000_000).contains(&us));
        last = us;
        let f = &row["data"];
        if f.as_object().is_some_and(|m| m.len() == 1)
            && (f["os_focus"].is_boolean()
                || f["os_dpi"].is_number()
                || serde_json::from_value::<[u32; 2]>(f["os_size"].clone()).is_ok())
        {
            continue;
        }
        events.push(f);
    }
    let [start, gpu, frames @ .., exit] = events.as_slice() else {
        anyhow::bail!("Missing events")
    };
    fields(start, &json!({"pid":pid,"desktop":desk,"input":"virtual"}))?;
    fields(
        gpu,
        &json!({"adapter":ADAPTER,"backend":"Vulkan","kind":"DiscreteGpu"}),
    )?;
    ensure!(
        *exit == result
            && (432..=4096).contains(&frames.len())
            && number(result, "elapsed_ms")?.abs_diff(last / 1000) < 100
    );
    fields(
        result,
        &json!({"profile":PROFILE,"passed":true,"controller":"Exited","desktop":desk,
        "scanout_verified":false,"system_input":false,"presented":frames.len(),"readbacks":SHOTS}),
    )?;
    let mut warm = 0;
    let mut hashes = Vec::new();
    let mut n = 0;
    for (index, f) in frames.iter().enumerate() {
        fields(f, &json!({"present":index+1,"size":[1280,800]}))?;
        let ready = number(f, "pending")? == 0
            && number(f, "columns")? == 16
            && number(f, "near")? == 128
            && number(f, "solid")? > 0
            && number(f, "photo")? > 0;
        if warm < 12 {
            fields(
                f,
                &json!({"step":null,"input":(index==0).then_some("Focus"),"apply":false,
                "page":"None","png":null,"rgba_sha256":null,"preset":"Custom","aa":"Taa","gi":false}),
            )?;
            warm = if ready { warm + 1 } else { 0 };
            continue;
        }
        ensure!(ready && n < 420);
        frame(f, n).with_context(|| format!("Invalid preference frame {n}"))?;
        if let Some(hash) = f["rgba_sha256"].as_str() {
            hashes.push(hash.to_owned());
        }
        n += 1;
    }
    ensure!(n == 420 && hashes.len() == SHOTS.len());
    Ok(hashes)
}

fn config(raw: &str) -> Result<()> {
    let mut map = BTreeMap::new();
    let mut section = "";
    for line in raw.lines().filter(|s| !s.is_empty()) {
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = name;
            continue;
        }
        let (key, value) = line.split_once('=').context("Invalid setting")?;
        ensure!(map.insert((section, key), value).is_none());
    }
    for section in ["video", "custom_quality"] {
        for (key, value) in [
            ("antialiasing", "\"taa\""),
            ("gi", "true"),
            ("particles", "2"),
            ("shadow", "2"),
        ] {
            ensure!(map.get(&(section, key)) == Some(&value));
        }
    }
    ensure!(
        map.get(&("other", "keep")) == Some(&"17")
            && map.get(&("video", "quality")) == Some(&"\"custom\"")
            && map.get(&("video", "fov")) == Some(&"83.0")
    );
    Ok(())
}

pub(super) fn verify(dir: &Path, report: &mut Value) -> Result<()> {
    menu::offline_files(dir, "native-quality.json")?;
    let out = dir.join("out");
    let user = dir.join("user");
    menu::user_files(&user, 0)?;
    let mut files = vec!["events.jsonl", "result.json"];
    files.extend(SHOTS);
    menu::inventory(&out, &files)?;
    let cfg = read(&user.join("settings.cfg"), 8192)?;
    config(std::str::from_utf8(&cfg)?)?;
    let events = read(&out.join("events.jsonl"), 8 << 20)?;
    let result = read(&out.join("result.json"), 8192)?;
    let rows = std::str::from_utf8(&events)?
        .lines()
        .map(|line| {
            ensure!(line.len() <= 4096);
            records::parse(line)
        })
        .collect::<Result<Vec<_>>>()?;
    let hashes = timeline(
        &rows,
        &records::parse(std::str::from_utf8(&result)?)?,
        report,
    )?;
    let mut evidence = json!({"settings":sha256(&cfg),"events":sha256(&events),"result":sha256(&result),
        "changes":8,"steps":420});
    for (i, name) in SHOTS.iter().enumerate() {
        let bytes = read(&out.join(name), 6 << 20)?;
        let pixels = audit::pixels(&bytes, [1280, 800])?;
        ensure!(sha256(&pixels) == hashes[i], "Mismatched frame for {name}");
        evidence[name] = json!(sha256(&bytes));
    }
    report["audit"] = evidence;
    Ok(())
}
