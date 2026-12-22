//! Audit both survival sessions from the presented frames, inputs and saved images.
use super::{
    audit,
    records::{self, number},
    sha256,
    world::{life_files, read},
    ADAPTER,
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path};

pub(super) const PROFILE: &str = "exa-native-life-v1";
pub(super) const SHOTS: [&str; 8] = [
    "alive.png",
    "injury.png",
    "draft.png",
    "fallen.png",
    "restored.png",
    "successor.png",
    "relic.png",
    "collected.png",
];
const STAGES: [&str; 8] = [
    "Alive",
    "Injury",
    "Draft",
    "Fallen",
    "Restored",
    "Successor",
    "Relic",
    "Collected",
];

const CLICKS: [(&str, usize, &str); 10] = [
    ("single", 0, "None"),
    ("survival", 0, "Survival"),
    ("view", 0, "None"),
    ("home", 4, "LeaveDead"),
    ("single", 4, "None"),
    ("survival", 4, "Survival"),
    ("successor", 5, "Successor"),
    ("view", 5, "None"),
    ("home", 8, "Disconnect"),
    ("quit", 8, "Exit"),
];

#[derive(Default)]
struct Plan {
    batches: u64,
    last: u64,
    clicks: usize,
    edge: usize,
    pixel: Value,
    slash: bool,
    draft: bool,
    moving: bool,
    walks: [usize; 2],
    swings: usize,
    picked: bool,
    escaped: bool,
    hit: bool,
}

pub(super) fn target(l: &Value, name: &str) -> Result<[f64; 2]> {
    if name == "view" {
        ensure!(l["panel"] == "None" && l["consumes"] == false && l["boxes"]["free"].is_array());
        return Ok([640., 400.]);
    }
    let [x, y, u, v]: [f64; 4] = serde_json::from_value(l["boxes"][name].clone())?;
    ensure!(0. <= x && x < u && u <= 1280. && 0. <= y && y < v && v <= 800.);
    Ok([(x + u) / 2., (y + v) / 2.])
}

impl Plan {
    fn input(&mut self, e: &Value, r: &Value, n: usize) -> Result<()> {
        let frame = number(r, "present")?;
        self.batches += 1;
        ensure!(
            frame > self.last
                && e["after_present"] == frame
                && e["batch"] == self.batches
                && self.batches <= 2048
        );
        if self.edge > 0 {
            ensure!(frame == self.last + 1);
        }
        self.last = frame;
        let kind = e["virtual"].as_str().context("No input")?;
        let fields = match kind {
            "focus" | "collect" => 4,
            "draft" | "left-up" => 5,
            "hover" => 6,
            "key" | "travel" => 7,
            "left-down" => 8,
            _ => anyhow::bail!("Unknown virtual event"),
        };
        ensure!(e.as_object().context("Missing input fields")?.len() == fields);
        if kind == "key" {
            ensure!(
                e["edges"] == json!(["down", "up"])
                    && e["ui_consumed"] == false
                    && e["capture"] == "Free"
            );
        }
        if self.batches == 1 {
            ensure!(kind == "focus" && frame == 1 && r["flow"] == "Home" && e["capture"] == "Free");
            return Ok(());
        }
        if matches!(kind, "hover" | "left-down" | "left-up") {
            let &(label, photos, _) = CLICKS.get(self.clicks).context("Excess click")?;
            let view = label == "view";
            ensure!(
                self.edge < 3
                    && kind == ["hover", "left-down", "left-up"][self.edge]
                    && e["target"] == label
                    && n == photos
            );
            if self.edge < 2 || !view {
                let center = target(&r["layout"], label)?;
                if self.edge == 0 {
                    self.pixel = e["pixel"].clone();
                }
                let pixel: [f64; 2] = serde_json::from_value(self.pixel.clone())?;
                ensure!(center
                    .into_iter()
                    .zip(pixel)
                    .all(|(a, b)| (a - b).abs() < 0.001));
                if self.edge < 2 {
                    ensure!(e["pixel"] == self.pixel);
                }
            }
            if self.edge == 1 {
                ensure!(e["ui_consumed"] == !view && e["handled"] == !view);
            }
            ensure!(
                e["capture"]
                    == if view && self.edge > 0 {
                        "Captured"
                    } else {
                        "Free"
                    }
            );
            self.edge += 1;
            return Ok(());
        }
        ensure!(self.edge == 0 && self.batches > 1);
        match (kind, n) {
            ("key", 2) => {
                ensure!(!self.slash && e["key"] == "Slash" && r["png"] == SHOTS[1]);
                self.slash = true;
            }
            ("draft", 2) => {
                ensure!(
                    self.slash
                        && !self.draft
                        && e["text"] == "unsent"
                        && e["capture"] == "Free"
                        && r["stage"] == "Text"
                        && r["layout"]["panel"] == "Journal"
                        && r["layout"]["editing"] == true
                );
                self.draft = true;
            }
            ("travel", 1 | 6) => {
                ensure!(
                    r["capture"] == "Captured"
                        && e["capture"] == "Captured"
                        && r["layout"]["panel"] == "None"
                        && r["stage"] == if n == 1 { "Approach" } else { "Return" }
                );
                if let Some(go) = e["walk_jump"].as_bool() {
                    ensure!(self.moving != go);
                    self.moving = go;
                    self.walks[usize::from(n == 6)] += usize::from(go);
                } else {
                    ensure!(e["walk_jump"].is_null());
                }
                if e["attack"] == true {
                    ensure!(n == 6 && !self.moving);
                    self.swings += 1;
                } else {
                    ensure!(e["attack"] == false);
                }
                let aim = &e["aim"];
                if aim.is_null() {
                    ensure!(e["walk_jump"] == false);
                } else {
                    ensure!(aim["virtual"] == "motion");
                    let [x, y, z]: [f64; 3] = serde_json::from_value(aim["point"].clone())?;
                    let [u, v, w]: [f64; 3] = serde_json::from_value(aim["eye"].clone())?;
                    let coord = |key: &str| aim[key].as_f64().context("Missing angle");
                    let yaw = (x - u).atan2(w - z);
                    let pitch = (y - v).atan2((x - u).hypot(z - w));
                    ensure!(
                        (coord("yaw")? + 0.0025 * coord("dx")? - yaw).abs() < 0.0001
                            && (coord("pitch")? - 0.0025 * coord("dy")? - pitch).abs() < 0.0001
                    );
                }
            }
            ("collect", 7) => {
                ensure!(
                    !self.picked
                        && !self.moving
                        && r["png"] == SHOTS[6]
                        && e["capture"] == "Captured"
                );
                self.picked = true;
            }
            ("key", 8) => {
                ensure!(e["key"] == "Escape" && !self.escaped && r["png"] == SHOTS[7]);
                self.escaped = true;
            }
            _ => anyhow::bail!("Unexpected virtual input after frame {frame}"),
        }
        Ok(())
    }
    fn frame(&mut self, r: &Value) -> Result<()> {
        let action = if self.edge == 3 {
            ensure!(number(r, "present")? == self.last + 1);
            let action = CLICKS[self.clicks].2;
            self.edge = 0;
            self.clicks += 1;
            action
        } else {
            "None"
        };
        ensure!(r["action"] == action);
        if r["stage"] == "Approach"
            && number(&r["authority"], "hp")? < 100
            && number(r, "particles")? > 0
        {
            self.hit = true;
        }
        Ok(())
    }
    fn finish(self) -> Result<u64> {
        ensure!(
            self.edge == 0
                && self.clicks == CLICKS.len()
                && self.slash
                && self.draft
                && self.picked
                && self.escaped
                && self.hit
                && !self.moving
                && self.swings > 0
                && self.walks.iter().all(|v| *v > 0)
        );
        Ok(self.batches)
    }
}

fn title(a: &Value) -> Result<&'static str> {
    match a["death"][1].as_str() {
        Some("Combat") => Ok("combat"),
        Some("BloodLoss") => Ok("blood_loss"),
        _ => anyhow::bail!("Unexpected death cause"),
    }
}

fn photo(r: &Value, i: usize) -> Result<()> {
    let a = &r["authority"];
    let l = &r["layout"];
    let b = &l["boxes"];
    records::fields(
        r,
        &json!({"stage":STAGES[i],"near":392,"pending":0,"columns":49,"flow":"World","ready":true,"connected":true,"running":true,"shutdown":false}),
    )?;
    ensure!(number(r, "solid")? > 0 && number(a, "player")? > 0);
    let free = matches!(i, 2..=4);
    ensure!(
        r["capture"] == if free { "Free" } else { "Captured" } && (number(r, "hand")? == 0) == free
    );
    ensure!(l["editing"] == (i == 2) && l["panel"] == if i == 2 { "Journal" } else { "None" });
    ensure!(a["life"] == if i < 5 { 1 } else { 2 } && a["dead"] == matches!(i, 3 | 4));
    let hp = number(a, "hp")?;
    match i {
        0 => ensure!(hp == 100 && a["revision"] == 0 && b["hp"].is_array()),
        1 | 2 => ensure!(
            (1..100).contains(&hp)
                && number(a, "cuts")? > 0
                && b[if i == 1 { "bleeding" } else { "draft" }].is_array()
        ),
        3 | 4 => ensure!(
            hp == 0
                && a["pending"] == 0
                && a["death"].is_array()
                && r["particles"] == 0
                && b[title(a)?].is_array()
                && b["hp"].is_null()
                && b["draft"].is_null()
                && ["location", "public", "successor"]
                    .iter()
                    .all(|k| b[*k].is_array())
        ),
        5 => ensure!(
            hp == 100 && a["revision"] == 0 && b["second"].is_array() && r["particles"] == 0
        ),
        6 => ensure!(hp > 0 && a["bag"]["reachable"] == true && b["relic"].is_array()),
        7 => ensure!(hp > 0 && b["relic"].is_null() && number(a, "revision")? > 0),
        _ => anyhow::bail!("Unexpected photo"),
    }
    Ok(())
}

pub(super) fn check_pixels(i: usize, rgba: &[u8], boxes: &Value) -> Result<()> {
    ensure!(rgba.len() == 1280 * 800 * 4);
    let pixel = |x: usize, y: usize| {
        let j = (y * 1280 + x) * 4;
        [rgba[j], rgba[j + 1], rgba[j + 2]]
    };
    let rect =
        |name: &str| -> Result<[f64; 4]> { Ok(serde_json::from_value(boxes[name].clone())?) };
    let sample = |[x, y, u, v]: [f64; 4]| -> Result<[usize; 4]> {
        ensure!(x >= 0. && y >= 0. && u > x && v > y && u <= 1280. && v <= 800.);
        let mut counts = [0; 4];
        for row in y as usize..v.ceil() as usize {
            for col in x as usize..u.ceil() as usize {
                let [r, g, b] = pixel(col, row);
                counts[0] += usize::from(r.min(g).min(b) > 168);
                counts[1] += usize::from(r > 170 && r > g.saturating_add(38));
                counts[2] += usize::from(r > 160 && g > 112 && r > b.saturating_add(60));
                counts[3] += usize::from(r.max(g).max(b) < 80);
            }
        }
        Ok(counts)
    };
    let labels: &[(&str, usize)] = match i {
        0 => &[("hp", 0)],
        1 => &[("hp", 1), ("bleeding", 1)],
        2 => &[("draft", 0), ("bleeding", 1), ("send", 2)],
        3 | 4 => &[
            (
                if boxes["combat"].is_array() {
                    "combat"
                } else if boxes["cold"].is_array() {
                    "cold"
                } else {
                    "blood_loss"
                },
                0,
            ),
            ("location", 1),
            ("public", 0),
            ("successor", 2),
            ("home", 0),
        ],
        5 => &[("second", 0), ("hp", 0)],
        6 => &[("second", 0), ("relic", 2)],
        7 => &[("second", 0), ("hp", 0)],
        8 => &[("hp", 0), ("relic", 2)],
        9 => &[("hp", 0), ("full", 1)],
        10 => &[("hp", 0)],
        _ => anyhow::bail!("Unknown image"),
    };
    for &(label, channel) in labels {
        let counts = sample(rect(label)?)?;
        ensure!(
            counts[channel] > 80 && counts[3] > 60,
            "Missing contrast in text region for shot {i}"
        );
    }
    if matches!(i, 0 | 1 | 5..=7) {
        // Compare the occupied part of slot four, below its always visible shortcut.
        let [x, _, _, y] = rect("4")?;
        let spacing = x - rect("3")?[0];
        ensure!((45.0..110.).contains(&spacing));
        let [white, _, _, dark] = sample([
            x + 0.06 * spacing,
            y + 2.,
            x + 0.78 * spacing,
            y + 0.54 * spacing,
        ])?;
        ensure!(
            dark > 400 && if i == 7 { white > 60 } else { white < 40 },
            "Unexpected fourth slot in shot {i}"
        );
    }
    if matches!(i, 6 | 8) {
        // The left quarter contains the pickup prompt, not just the central terrain hint.
        let [x, y, u, v] = rect("relic")?;
        ensure!(sample([x, y, x + (u - x) * 0.25, v])?[2] > 70);
    }
    if matches!(i, 0 | 1 | 5) {
        for (edge, inside) in [(2, 9), (1277, 1270)] {
            let mut red = 0;
            for y in 0..800 {
                let [r, g, _] = pixel(edge, y);
                let [rr, gg, _] = pixel(inside, y);
                if i32::from(r) - i32::from(g) > i32::from(rr) - i32::from(gg) + 16 {
                    red += 1;
                }
            }
            ensure!(
                if i == 1 { red >= 450 } else { red < 320 },
                "Unexpected injury stripe length {red}"
            );
        }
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
            "timeout":false,"host":"wgpu","mode":"native-life","profile":PROFILE,"adapter":ADAPTER}),
    )?;
    ensure!(events.ends_with(b"\n"));
    let mut frames = 0;
    let mut clock = 0;
    let mut phase = 0;
    let mut previous = Value::Null;
    let mut plan = Plan::default();
    let mut shots = Vec::new();
    let mut stops = 0;
    let mut session = None;
    let mut restored = None;
    let mut succeeded = false;
    let mut collected = false;
    let mut death: Option<Value> = None;
    let mut last_tick = 0;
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
                plan.input(&row, &previous, shots.len())
                    .with_context(|| format!("Input following {frames}"))?;
            }
            _ if fields.contains_key("present") => {
                frames += 1;
                ensure!(row["present"] == frames && row["size"] == json!([1280, 800]));
                plan.frame(&row)
                    .with_context(|| format!("Frame {frames}"))?;
                let a = &row["authority"];
                if row["flow"] == "World" {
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
                    let dead = a["dead"].as_bool().context("Missing death state")?;
                    let second = a["life"] == 2;
                    let bag = &a["bag"];
                    let recovered =
                        second && a["old_tool"].as_bool().context("Missing tool state")?;
                    ensure!(second || (a["life"] == 1 && !succeeded));
                    ensure!(!collected || recovered);
                    succeeded |= second;
                    collected |= recovered;
                    let nearby = if second {
                        let prior = &death.as_ref().context("No prior death")?[4];
                        let [x, y, z]: [f32; 3] = serde_json::from_value(a["position"].clone())?;
                        let [u, v, w]: [f32; 3] = serde_json::from_value(prior.clone())?;
                        let visible = !recovered
                            && ((x - u).powi(2) + (y - v).powi(2) + (z - w).powi(2)).sqrt() <= 16.;
                        if visible {
                            ensure!(bag["position"] == *prior);
                        }
                        visible
                    } else {
                        false
                    };
                    ensure!(number(&row, "bags")? == u64::from(dead || nearby));
                    if dead || nearby {
                        ensure!(bag["id"] == 1 && bag["stacks"] == 4);
                    } else {
                        ensure!(bag.is_null());
                    }
                    if dead {
                        ensure!(
                            !second
                                && a["hp"] == 0
                                && a["wear"] == json!([])
                                && row["hand"] == 0
                                && row["particles"] == 0
                                && row["capture"] == "Free"
                                && a["old_tool"] == false
                        );
                        ensure!(
                            a["death"].is_array()
                                && death.get_or_insert_with(|| a["death"].clone()) == &a["death"]
                                && matches!(a["death"][1].as_str(), Some("Combat" | "BloodLoss"))
                                && a["death"][2] == a["position"]
                                && a["death"][3] == bag["id"]
                                && a["death"][4] == bag["position"]
                                && a["death"][5] == a["cuts"]
                                && number(a, "cuts")? > 0
                        );
                    } else if second {
                        ensure!(
                            plan.clicks >= 7
                                && stops == 1
                                && a["death"].is_null()
                                && number(a, "hp")? > 0
                        );
                        let wear: Vec<u64> = serde_json::from_value(a["wear"].clone())?;
                        ensure!(!wear.is_empty() && (1..=60).contains(&wear[0]));
                        ensure!(number(a, "revision")? == 60 - wear[0] + u64::from(recovered));
                        if recovered {
                            ensure!(plan.picked && wear.len() == 2 && wear[1] == 60);
                        } else {
                            ensure!(wear.len() == 1);
                        }
                    } else {
                        ensure!(
                            death.is_none()
                                && stops == 0
                                && a["old_tool"] == true
                                && a["wear"] == json!([60])
                                && a["revision"] == 0
                                && number(a, "hp")? > 0
                        );
                    }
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
                    ensure!(stops < 2 && shots.len() == 4 * (stops + 1));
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
                    ensure!(digest.len() == 64 && reads.insert(digest.to_owned()));
                    shots.push(json!({"file":name,"present":frames,"us":us,"source":row["source"],"authority":a,"boxes":row["layout"]["boxes"],"rgba":digest}));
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
    ensure!(phase == 3 && stops == 2 && collected && shots.len() == SHOTS.len());
    let count = plan.finish()?;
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

fn bound(shot: &Value, digest: &str) -> Result<()> {
    ensure!(shot["rgba"] == digest, "Readback mismatch");
    Ok(())
}

pub(super) fn verify(dir: &Path, report: &mut Value) -> Result<()> {
    let disk = life_files(dir)?;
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
    review["disk"] = disk;
    report["audit"] = review;
    report["sha256"] = hashes;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires native-life window evidence"]
    fn review_captured_life() -> Result<()> {
        use super::super::{path, tag, Mode};
        let id = std::env::var("EXA_R10_LIFE_ID")?;
        tag(Mode::Life, std::slice::from_ref(&id))?;
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let dir = repo.join("target").join(format!("r10-native-{id}"));
        life_files(&dir)?;
        let load = |p: &Path, max| records::parse(std::str::from_utf8(&read(p, max)?)?);
        let mut report = load(&dir.join("native-life.json"), 1 << 20)?;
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
            ("draft.png", "/layout/editing", json!(false)),
            ("fallen.png", "/hand", json!(1)),
            ("restored.png", "/authority/death/0", json!(null)),
            ("successor.png", "/authority/old_tool", json!(true)),
            ("relic.png", "/authority/bag/reachable", json!(false)),
            ("collected.png", "/bags", json!(1)),
        ] {
            reject(&format!(r#""png":"{name}""#), pointer, value)?;
        }
        for (needle, pointer, value) in [
            (r#""virtual":"left-down""#, "/pixel/0", json!(0)),
            (r#""virtual":"left-down""#, "/ui_consumed", Value::Null),
            (r#""virtual":"left-down""#, "/handled", Value::Null),
            (r#""virtual":"draft""#, "/text", json!("sent")),
            (r#""virtual":"key""#, "/edges", json!(["up", "down"])),
            (r#""virtual":"travel""#, "/aim/dx", json!(1e5)),
            (r#""virtual":"collect""#, "/after_present", json!(1)),
            (r#""action":"Successor""#, "/action", json!("None")),
            (r#""action":"LeaveDead""#, "/action", json!("None")),
            (
                r#""png":"relic.png""#,
                "/authority/bag/position/0",
                json!(1e5),
            ),
            (r#""png":"relic.png""#, "/source", json!(123456)),
            (
                r#""png":"restored.png""#,
                "/source",
                report["audit"]["shots"][3]["source"].clone(),
            ),
        ] {
            reject(needle, pointer, value)?;
        }
        eprintln!("Rejected {n} altered events");
        Ok(())
    }
    #[test]
    fn press_requires_explicit_delivery_at_the_original_pixel() {
        let layout = json!({"boxes":{(CLICKS[0].0):[20.,40.,40.,60.]}});
        let row = json!({"present":3,"layout":layout});
        let press = json!({"after_present":3,"batch":3,"virtual":"left-down","target":CLICKS[0].0,
            "capture":"Free","pixel":[30.,50.],"handled":true,"ui_consumed":true});
        let apply = |event: &Value| {
            let mut p = Plan {
                batches: 2,
                last: 2,
                edge: 1,
                pixel: press["pixel"].clone(),
                ..Plan::default()
            };
            p.input(event, &row, 0)
        };
        apply(&press).unwrap();
        for (field, bad) in [
            ("ui_consumed", Value::Null),
            ("handled", Value::Null),
            ("pixel", json!([31., 50.])),
            ("after_present", json!(2)),
        ] {
            let mut changed = press.clone();
            changed[field] = bad;
            assert!(apply(&changed).is_err());
        }
    }
    #[test]
    fn reject_death_while_holding_a_tool() {
        let row = json!({"flow":"World","stage":"Fallen","near":392,"columns":49,"pending":0,"ready":true,"connected":true,"running":true,"shutdown":false,"solid":12,"hand":0,"capture":"Free","particles":0,"authority":{"player":1,"dead":true,"hp":0,"life":1,"pending":0,"death":[1,"Combat"]},"layout":{"editing":false,"panel":"None","boxes":{"combat":[],"location":[],"public":[],"successor":[]}}});
        photo(&row, 3).unwrap();
        for (key, bad) in [
            ("hand", json!(1)),
            ("particles", json!(1)),
            ("capture", json!("Captured")),
        ] {
            let mut changed = row.clone();
            changed[key] = bad;
            assert!(photo(&changed, 3).is_err());
        }
    }
}
