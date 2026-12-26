//! Review native terrain coverage and resets from the captured window, independently of the driver.
use super::{
    audit,
    records::{self, number},
    sha256,
    world::{horizon_files, read},
    ADAPTER,
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path};

#[path = "horizon/inputs.rs"]
mod inputs;
#[path = "horizon/lighting.rs"]
mod lighting;

pub(super) const PROFILE: &str = "exa-native-horizon-v4";
pub(super) const SHOTS: [&str; 5] = [
    "forest.png",
    "west.png",
    "desert.png",
    "return.png",
    "landing.png",
];
const FOREST: [f64; 3] = [-191.5, 53., 0.5];
const DESERT: [f64; 3] = [192.5, 88., 16.5];

fn scalar(v: &Value) -> Result<f64> {
    v.as_f64().context("Missing coordinate")
}

fn at(v: &Value, p: [f64; 3]) -> Result<()> {
    let xyz: [f64; 3] = serde_json::from_value(v.clone())?;
    ensure!(
        xyz.into_iter().zip(p).all(|(x, y)| (x - y).abs() < 0.1),
        "Wrong viewpoint"
    );
    Ok(())
}

fn vegetation(row: &Value, settled: bool) -> Result<()> {
    let v = &row["terrain"]["vegetation"];
    let count = |key| number(v, key);
    let batches = count("batches")?;
    let instances = count("instances")?;
    let calls = count("calls")?;
    let submitted = count("submitted")?;
    ensure!(v["capped"].is_boolean() && batches <= 512 && instances <= 16384);
    ensure!(instances >= batches && instances <= batches * 256);
    ensure!(
        calls <= batches
            && submitted >= calls
            && submitted <= instances
            && submitted <= calls * 256
    );
    ensure!(count("pending")? <= 512 && count("uploads")? <= 6 && count("uploads")? <= batches);
    if row["flow"] == "Home" {
        ensure!(batches == 0 && count("pending")? == 0 && v["capped"] == false);
    }
    if settled {
        ensure!(calls > 0 && count("pending")? == 0 && count("uploads")? == 0);
    }
    Ok(())
}

fn view(row: &Value, index: usize) -> Result<()> {
    vegetation(row, true)?;
    lighting::settled(row)?;
    let t = &row["terrain"];
    let cut = &t["coverage"];
    let v = &row["view"];
    records::fields(
        row,
        &json!({"near":392,"columns":49,"pending":0,"flow":"World","ready":true,"connected":true,"running":true,"shutdown":false}),
    )?;
    ensure!(row["layout"]["panel"] == "None" && number(v, "ack")? > 0 && v["fov"] == 72);
    ensure!(
        number(t, "draws")? > 0
            && t["photo"] == row["solid"]
            && number(t, "draws")? <= number(t, "photo")?
    );
    ensure!(
        matches!(cut["level"].as_str(), Some("Guard" | "Full"))
            && cut["guard"] == 81
            && cut["fallback"] == 0
    );
    if index == 0 {
        records::fields(
            cut,
            &json!({"roots":81,"columns":82944,"level":"Full","wanted":581,
            "received":581,"uploaded":581,"outdated":0,"staged":0}),
        )?;
        records::fields(t, &json!({"pending":0,"in_flight":0,"ready":0}))?;
    }
    ensure!(v["flying"] == (index != 4));
    let pos: [f64; 3] = serde_json::from_value(v["position"].clone())?;
    let [x, y, z] = pos;
    at(&v["eye"], [x, y + 1.58, z])?;
    let center = [x, z].map(|v| (v / 16.).floor() as i32);
    ensure!(row["center"] == json!(center));
    match index {
        0 | 3 => at(&v["position"], FOREST)?,
        1 => {
            ensure!((-240.0..=-202.).contains(&x));
            at(&v["position"], [x, 53., 0.5])?;
            ensure!(scalar(&v["yaw"])?.abs() < 1e-4 && (scalar(&v["pitch"])? + 0.55).abs() < 1e-4);
        }
        2 => at(&v["position"], DESERT)?,
        4 => {
            ensure!(v["ground"] == true);
            at(&v["position"], [-191.5, 43.002, 0.5])?;
        }
        _ => anyhow::bail!("Extra view"),
    }
    if matches!(index, 0 | 2 | 3) {
        let expected = if index == 3 {
            std::f64::consts::TAU - 0.35_f64.atan()
        } else {
            0.35_f64.atan()
        };
        ensure!((scalar(&v["yaw"])? - expected).abs() < 1e-4);
        ensure!((scalar(&v["pitch"])? + 0.28_f64.atan2(0.35_f64.hypot(1.))).abs() < 1e-4);
    }
    Ok(())
}

fn timeline(events: &[u8], result: &Value, report: &Value) -> Result<Value> {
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
            "timeout":false,"host":"wgpu","mode":"native-horizon","profile":PROFILE,"adapter":ADAPTER}),
    )?;
    ensure!(events.ends_with(b"\n"));
    let mut frames = 0;
    let mut clock = 0;
    let mut phase = 0;
    let mut previous = Value::Null;
    let mut batches = inputs::Plan::default();
    let mut shots = Vec::new();
    let mut stops = 0;
    let mut generation = None;
    let mut last_epoch = 0;
    let mut reads = BTreeSet::new();
    let mut gpu = Value::Null;
    for line in std::str::from_utf8(events)?.split_terminator('\n') {
        ensure!(line.len() <= 8192 && phase < 3);
        let mut event = records::parse(line)?;
        let us = number(&event, "us")?;
        ensure!((clock..210_000_000).contains(&us));
        clock = us;
        let row = event["data"].take();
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
                batches
                    .input(&row, &previous, frames)
                    .with_context(|| format!("Input after frame {frames}"))?;
            }
            _ if fields.contains_key("present") => {
                frames += 1;
                ensure!(row["present"] == frames && row["size"] == json!([1280, 800]));
                let t = &row["terrain"];
                ensure!(
                    number(t, "installs")? <= 1
                        && number(t, "attempts")? <= 2
                        && number(t, "ready")? <= 3
                        && number(t, "in_flight")? <= 3
                );
                ensure!(number(&row, "raw")? <= 48 << 20);
                vegetation(&row, false)?;
                lighting::check(&row, &previous)
                    .with_context(|| format!("Lighting at {frames}"))?;
                if let Some(cut) = t.get("coverage") {
                    ensure!(
                        number(cut, "nodes")? <= 1536
                            && number(cut, "vertices")? <= 1536 * 24576
                            && number(cut, "fallback")? <= 96
                    );
                    ensure!(
                        number(cut, "roots")? <= 81
                            && number(cut, "columns")? <= 82944
                            && number(cut, "guard")? <= 81
                    );
                }
                if row["flow"] == "World" {
                    let ids = (number(&row, "generation")?, number(&row, "source")?);
                    if let Some((old, prior, session)) = generation {
                        if stops == 1 && session == 0 {
                            ensure!(ids.0 > old && ids.1 != prior);
                        } else {
                            ensure!(ids == (old, prior));
                        }
                    }
                    generation = Some((ids.0, ids.1, stops));
                    let epoch = number(&row, "epoch")?;
                    ensure!(epoch >= last_epoch);
                    last_epoch = epoch;
                }
                if row["flow"] == "Home" {
                    ensure!(
                        row["source"].is_null()
                            && row["raw"] == 0
                            && row["near"] == 0
                            && t["draws"] == 0
                            && t.get("coverage").is_none()
                    );
                    ensure!(
                        row["running"] == false
                            && row["connected"] == false
                            && row["shutdown"] == false
                    );
                }
                if row.get("manifest_bytes").is_some() {
                    ensure!(
                        row["stage"] == "Stop"
                            && row["flow"] == "Home"
                            && number(&row, "manifest_bytes")? > 8
                    );
                    ensure!(stops < 2 && shots.len() == 4 + stops && last_epoch > 0);
                    stops += 1;
                    last_epoch = 0;
                }
                batches
                    .frame(&row, us, shots.len())
                    .with_context(|| format!("Frame {frames}"))?;
                if row["stage"] == "Photo" {
                    let index = shots.len();
                    let name = SHOTS.get(index).context("Extra photo")?;
                    ensure!(
                        row["png"] == *name
                            && previous["stage"] == "Survey"
                            && previous["epoch"] == row["epoch"]
                    );
                    let digest = row["rgba"].as_str().context("Missing RGBA digest")?;
                    ensure!(digest.len() == 64 && reads.insert(digest.to_owned()));
                    view(&previous, index).with_context(|| format!("Before {name}"))?;
                    view(&row, index).with_context(|| format!("During {name}"))?;
                    shots.push(json!({"file":name,"present":frames,"us":us,"view":row["view"],
                        "epoch":row["epoch"],"generation":row["generation"],"terrain":t,"rgba":digest}));
                } else {
                    ensure!(row["png"].is_null() && row["rgba"].is_null());
                }
                previous = row;
            }
            _ => {
                ensure!(&row == result && previous["action"] == "Exit");
                phase = 3;
            }
        }
    }
    ensure!(phase == 3 && stops == 2 && shots.len() == SHOTS.len());
    let count = batches.finish()?;
    records::fields(
        result,
        &json!({"controller":"Exited","desktop":desktop,"passed":true,"system_input":false,
        "scanout_verified":false,"readbacks":SHOTS,"presented":frames,"batches":count,"profile":PROFILE,"stops":2}),
    )?;
    ensure!(number(result, "elapsed_ms")? < 210000);
    Ok(
        json!({"gpu":gpu,"shots":shots,"frames":frames,"batches":count,"stops":stops,"elapsed_ms":result["elapsed_ms"]}),
    )
}

pub(super) fn verify(dir: &Path, report: &mut Value) -> Result<()> {
    let disk = horizon_files(dir)?;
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
        ensure!(
            review["shots"][i]["rgba"] == sha256(&rgba),
            "Readback mismatch for {name}"
        );
        hashes[name] = json!(sha256(&png));
    }
    review["disk"] = disk;
    report["audit"] = review;
    report["sha256"] = hashes;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires native-horizon window evidence"]
    fn review_captured_horizon() -> Result<()> {
        use super::super::{path, tag, Mode};
        let id = std::env::var("EXA_R10_HORIZON_ID")?;
        tag(Mode::Horizon, std::slice::from_ref(&id))?;
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let dir = repo.join("target").join(format!("r10-native-{id}"));
        horizon_files(&dir)?;
        let load = |p: &Path, max| records::parse(std::str::from_utf8(&read(p, max)?)?);
        let mut report = load(&dir.join("native-horizon.json"), 1 << 20)?;
        let build = load(&dir.with_extension("build.json"), 1 << 20)?;
        let exe = repo.join("target").join("debug").join("exa.exe");
        ensure!(
            report["passed"] == true && report["build"] == build && report["run"] == path(&dir)?
        );
        ensure!(
            report["command"] == json!([path(&exe)?])
                && build["artifact"]["executable"] == path(&exe)?
        );
        let original = report.clone();
        verify(&dir, &mut report)?;
        ensure!(original == report, "Capture review changed");
        let out = dir.join("out");
        let result = load(&out.join("result.json"), 8192)?;
        let bytes = read(&out.join("events.jsonl"), 64 << 20)?;
        let events = std::str::from_utf8(&bytes)?;
        let mut changes = 0;
        for (pattern, pointer, replacement) in [
            (
                r#""png":"forest.png""#,
                "/terrain/coverage/roots",
                json!(80),
            ),
            (r#""png":"west.png""#, "/terrain/draws", json!(0)),
            (r#""png":"west.png""#, "/terrain/lighting/frame", json!(1)),
            (
                r#""png":"west.png""#,
                "/terrain/lighting/contacts",
                json!(false),
            ),
            (
                r#""png":"return.png""#,
                "/terrain/lighting/reflections",
                json!(false),
            ),
            (
                r#""png":"desert.png""#,
                "/terrain/lighting/terrain/3",
                json!(0),
            ),
            (
                r#""png":"landing.png""#,
                "/terrain/lighting/foliage/3",
                json!(0),
            ),
            (
                r#""png":"forest.png""#,
                "/terrain/lighting/blend",
                json!(0.9),
            ),
            (
                r#""png":"return.png""#,
                "/terrain/lighting/samples",
                json!(1),
            ),
            (
                r#""png":"west.png""#,
                "/terrain/vegetation/pending",
                json!(1),
            ),
            (
                r#""png":"landing.png""#,
                "/terrain/vegetation/calls",
                json!(0),
            ),
            (
                r#""png":"forest.png""#,
                "/terrain/vegetation/submitted",
                json!(0),
            ),
            (
                r#""png":"return.png""#,
                "/terrain/vegetation/uploads",
                json!(7),
            ),
            (
                r#""png":"desert.png""#,
                "/terrain/coverage/guard",
                json!(80),
            ),
            (r#""png":"return.png""#, "/view/yaw", json!(0.35f64.atan())),
            (r#""png":"landing.png""#, "/view/flying", json!(true)),
            (r#""command":"fly on""#, "/command", json!("fly off")),
            (r#""virtual":"left-down""#, "/pixel/0", json!(0)),
            (r#""virtual":"strafe""#, "/pressed", json!(false)),
            (r#""manifest_bytes":"#, "/manifest_bytes", json!(0)),
        ] {
            let line = events
                .lines()
                .find(|s| s.contains(pattern))
                .context("Missing test event")?;
            let mut row = records::parse(line)?;
            let field = row["data"]
                .pointer_mut(pointer)
                .context("Missing test field")?;
            ensure!(*field != replacement);
            *field = replacement;
            let changed = events.replacen(line, &row.to_string(), 1);
            ensure!(
                timeline(changed.as_bytes(), &result, &report).is_err(),
                "Accepted {pointer}"
            );
            changes += 1;
        }
        let mut substitutions = 0;
        for (i, name) in SHOTS.iter().enumerate() {
            let png = read(&out.join(name), 8 << 20)?;
            let rgba = sha256(&audit::pixels(&png, [1280, 800])?);
            for j in 0..SHOTS.len() {
                let expected = &report["audit"]["shots"][j]["rgba"];
                ensure!((expected == &rgba) == (i == j));
                substitutions += usize::from(i != j);
            }
        }
        ensure!(substitutions == 20);
        println!("Verified five RGBA bindings and rejected {substitutions} swaps and {changes} event changes");
        Ok(())
    }

    fn survey() -> Value {
        json!({"flow":"World","running":true,"connected":true,"shutdown":false,"ready":true,
            "center":[-12,0],"near":392,"pending":0,"columns":49,"solid":330,
            "layout":{"panel":"None"},"view":{"eye":[-191.5,54.58,0.5],"position":FOREST,
                "yaw":0.35f64.atan(),"pitch":-0.28f64.atan2(0.35f64.hypot(1.)),"ack":12,
                "fov":72,"flying":true,"ground":false},
            "terrain":{"draws":250,"photo":330,"in_flight":0,"ready":0,"pending":0,
                "lighting":{"contacts":true,"reflections":true,"destination":true,"frame":37,"blend":1,"uploads":0,"layers":4,"resolution":1536,"samples":4,"terrain":[1,3,7,12],"foliage":[0,1,2,3]},
                "vegetation":{"batches":3,"calls":2,"instances":40,"submitted":27,"pending":0,"uploads":0,"capped":false},
                "coverage":{"guard":81,"level":"Full","roots":81,"columns":82944,
                    "wanted":581,"received":581,"uploaded":581,"staged":0,"fallback":0,"outdated":0}}})
    }

    #[test]
    fn forest_requires_a_complete_horizon_and_real_draws() -> Result<()> {
        let a = survey();
        view(&a, 0)?;
        for (path, value) in [
            ("/terrain/coverage/level", json!("Guard")),
            ("/terrain/coverage/roots", json!(80)),
            ("/terrain/coverage/columns", json!(82943)),
            ("/terrain/coverage/uploaded", json!(580)),
            ("/terrain/coverage/outdated", json!(1)),
            ("/terrain/coverage/staged", json!(1)),
            ("/terrain/coverage/fallback", json!(1)),
            ("/terrain/ready", json!(1)),
            ("/terrain/draws", json!(0)),
            ("/terrain/photo", json!(0)),
            ("/terrain/lighting/frame", json!(36)),
            ("/terrain/lighting/blend", json!(0.99)),
            ("/terrain/lighting/resolution", json!(1024)),
            ("/terrain/lighting/samples", json!(1)),
            ("/terrain/lighting/contacts", json!(false)),
            ("/terrain/lighting/reflections", Value::Null),
            ("/terrain/lighting/foliage/3", json!(0)),
            ("/terrain/lighting/destination", json!(false)),
            ("/terrain/vegetation/calls", json!(4)),
            ("/terrain/vegetation/batches", json!(513)),
            ("/terrain/vegetation/instances", json!(16385)),
            ("/terrain/vegetation/submitted", json!(41)),
            ("/terrain/vegetation/capped", Value::Null),
            ("/terrain/vegetation/pending", json!(1)),
            ("/terrain/vegetation/uploads", json!(1)),
            ("/view/eye/0", json!(-191.8)),
            ("/pending", json!(1)),
            ("/center/0", json!(-11)),
            ("/view/pitch", json!(0)),
        ] {
            let mut b = a.clone();
            *b.pointer_mut(path).unwrap() = value;
            ensure!(view(&b, 0).is_err(), "Accepted {path}");
        }
        Ok(())
    }

    #[test]
    fn return_accepts_guard_but_landing_requires_gravity() -> Result<()> {
        let mut v = survey();
        ensure!(view(&v, 3).is_err());
        v["view"]["yaw"] = json!(std::f64::consts::TAU - 0.35_f64.atan());
        v["terrain"]["coverage"]["level"] = json!("Guard");
        v["terrain"]["coverage"]["columns"] = json!(729);
        v["terrain"]["coverage"]["roots"] = json!(0);
        view(&v, 3)?;
        ensure!(view(&v, 2).is_err() && view(&v, 4).is_err());
        v["view"]["position"][1] = json!(43.002);
        v["view"]["eye"][1] = json!(44.582);
        v["view"]["flying"] = json!(false);
        ensure!(view(&v, 4).is_err());
        v["view"]["ground"] = json!(true);
        view(&v, 4)?;
        v["terrain"]["coverage"]["guard"] = json!(80);
        ensure!(view(&v, 4).is_err());
        Ok(())
    }
}
