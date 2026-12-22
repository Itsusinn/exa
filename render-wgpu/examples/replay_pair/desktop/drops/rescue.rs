//! Independently replay both roles. Neither participant can certify its peer.
use super::*;
use records::{fields, number};
use std::collections::BTreeSet;

type Photo = (&'static str, &'static str, usize);
const OWNER: [Photo; 4] = [
    ("Death", "death.png", 3),
    ("Restored", "rejoin.png", 4),
    ("Bag", "inherit.png", 6),
    ("Empty", "balance.png", 7),
];
const HELPER: [Photo; 3] = [
    ("Bag", "public.png", 8),
    ("Rejected", "full.png", 9),
    ("Empty", "empty.png", 10),
];

fn inventory(a: &Value, owner: bool) -> Result<()> {
    let entries = a["slots"].as_array().context("No inventory")?;
    let second = a["life"] == 2;
    let picked = number(a, "revision")? == 1;
    ensure!(number(a, "revision")? <= 1 && (!owner || second || !picked));
    let mut at = 0;
    for i in 0..36 {
        let (item, qty) = match i {
            0 => ("exa:crowbar", 1),
            3 if owner && picked => ("exa:crowbar", 1),
            1 => (
                "exa:ration",
                match (owner, picked) {
                    (true, false) => 2,
                    (true, true) => 3,
                    (false, false) => 63,
                    (false, true) => 64,
                },
            ),
            2 | 8 => (
                if i == 8 {
                    "exa:bandage"
                } else {
                    "exa:drinking_water"
                },
                match (owner, picked) {
                    (true, false) => 2,
                    (true, true) => 4,
                    _ => 64,
                },
            ),
            _ if !owner => ("exa:ration", 64),
            _ => continue,
        };
        let v = entries.get(at).context("Missing occupied slot")?;
        ensure!(
            v[0] == i
                && v[1] == item
                && v[2] == qty
                && v.as_array().is_some_and(|row| row.len() == 4)
        );
        if item == "exa:crowbar" {
            ensure!(v[3]
                .as_str()
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())));
        } else {
            ensure!(v[3].is_null());
        }
        at += 1;
    }
    ensure!(at == entries.len());
    Ok(())
}

fn stages(owner: bool) -> &'static [&'static str] {
    if owner {
        &[
            "Focus",
            "Join",
            "Death",
            "WaitHelper",
            "Leave",
            "Rejoin",
            "Restored",
            "Spawn",
            "CaptureView",
            "Watch",
            "Bag",
            "Empty",
            "Finish",
        ]
    } else {
        &[
            "Focus",
            "Join",
            "CaptureView",
            "Watch",
            "Bag",
            "Partial",
            "Cooldown",
            "Rejected",
            "Empty",
            "Finish",
        ]
    }
}

#[derive(Default)]
struct Actions {
    batches: usize,
    edge: usize,
    pixel: Value,
    expected: Option<&'static str>,
}

impl Actions {
    fn check(&mut self, row: &Value, n: usize, owner: bool) -> Result<()> {
        let e = &row["input"];
        let stage = row["stage"].as_str().context("Missing step")?;
        let expected = self.expected.take().unwrap_or("None");
        ensure!(row["action"] == expected);
        if expected != "None" {
            ensure!(e.is_null() && row["authority"]["death"].is_array());
            ensure!(
                row["after_flow"]
                    == if expected == "LeaveDead" {
                        "Stopping"
                    } else {
                        "World"
                    }
            );
            return Ok(());
        }
        if e.is_null() {
            ensure!(self.edge == 0 && stage != "Focus");
            return Ok(());
        }
        self.batches += 1;
        ensure!(e["batch"] == self.batches);
        let label = match (owner, stage) {
            (true, "WaitHelper" | "Leave") if n == 1 && e["virtual"] != "reconnect" => Some("home"),
            (true, "Restored" | "Spawn") if n == 2 => Some("successor"),
            (_, "CaptureView" | "Watch") if e["virtual"] != "motion" => Some("view"),
            _ => None,
        };
        if let Some(label) = label {
            let view = label == "view";
            ensure!(
                e["target"] == label
                    && e["virtual"] == ["hover", "left-down", "left-up"][self.edge]
            );
            ensure!(
                row["capture"]
                    == if self.edge == 2 && view {
                        "Captured"
                    } else {
                        "Free"
                    }
            );
            ensure!(
                e["capture"]
                    == if self.edge >= 1 && view {
                        "Captured"
                    } else {
                        "Free"
                    }
            );
            if self.edge == 0 {
                self.pixel = e["pixel"].clone();
            }
            if self.edge < 2 || !view {
                let point: [f64; 2] = serde_json::from_value(self.pixel.clone())?;
                let center = life::target(&row["layout"], label)?;
                ensure!(point
                    .into_iter()
                    .zip(center)
                    .all(|(x, y)| (x - y).abs() < 0.001));
            }
            if self.edge < 2 {
                ensure!(e["pixel"] == self.pixel);
            }
            if self.edge == 1 {
                ensure!(e["ui_consumed"] == !view && e["handled"] == !view);
            }
            if self.edge == 2 && !view {
                self.expected = Some(if label == "home" {
                    "LeaveDead"
                } else {
                    "Successor"
                });
            }
            self.edge = (self.edge + 1) % 3;
            return Ok(());
        }
        ensure!(self.edge == 0);
        let kind = e["virtual"].as_str().context("Unidentified input")?;
        match (stage, kind) {
            ("Focus", "focus") => ensure!(n == 0 && self.batches == 1),
            ("Leave", "reconnect") => ensure!(
                owner
                    && n == 1
                    && row["flow"] == "Home"
                    && row["connected"] == false
                    && row["source"].is_null()
            ),
            ("Watch", "motion") => {
                let bag: [f64; 3] = serde_json::from_value(row["authority"]["bag"][1].clone())?;
                let mut aim = bag;
                aim[1] += 0.25;
                let point: [f64; 3] = serde_json::from_value(e["point"].clone())?;
                ensure!(aim
                    .into_iter()
                    .zip(point)
                    .all(|(a, b)| (a - b).abs() < 1e-4));
                let [x, y, z]: [f64; 3] = serde_json::from_value(e["eye"].clone())?;
                let [dx, dy, dz] = [aim[0] - x, aim[1] - y, aim[2] - z];
                let value = |k: &str| e[k].as_f64().context("Missing angle");
                ensure!((dx.atan2(-dz) - value("yaw")? - value("dx")? * 0.0025).abs() < 1e-4);
                ensure!(
                    (value("pitch")? - dy.atan2(dx.hypot(dz)) - value("dy")? * 0.0025).abs() < 1e-4
                );
            }
            ("Bag" | "Cooldown", "collect") => {
                ensure!(
                    row["capture"] == "Captured"
                        && row["authority"]["bag"][3] == true
                        && e["edges"] == json!(["down", "up"])
                );
                ensure!(if stage == "Bag" {
                    row["png"].is_string() && row["authority"]["revision"] == 0
                } else {
                    !owner && n == 1 && row["authority"]["revision"] == 1
                });
            }
            ("Finish", "exit") => ensure!(row["authority"]["bag"].is_null()),
            _ => bail!("Unscheduled input"),
        }
        Ok(())
    }
}

fn shutdown(row: &Value) -> Result<()> {
    fields(
        row,
        &json!({"stage":"Done","flow":"Stopping","after_flow":"Stopping","source":null,
        "authority":null,"connected":false,"hand":0,"bags":0,"action":"None","capture":"Free","png":null,"rgba":null}),
    )?;
    ensure!(row.get("input").is_none());
    Ok(())
}

#[test]
fn shutdown_allows_only_empty_disconnected_frames() -> Result<()> {
    let f = json!({"stage":"Done","flow":"Stopping","after_flow":"Stopping","source":null,
        "authority":null,"connected":false,"hand":0,"bags":0,"action":"None","capture":"Free","png":null,"rgba":null});
    shutdown(&f)?;
    for (key, value) in [
        ("input", json!({"virtual":"exit"})),
        ("connected", json!(true)),
        ("source", json!(2)),
        ("bags", json!(1)),
        ("png", json!("empty.png")),
        ("flow", json!("World")),
    ] {
        let mut bad = f.clone();
        bad[key] = value;
        ensure!(shutdown(&bad).is_err());
    }
    Ok(())
}

fn timeline(frames: &[Value], owner: bool) -> Result<Value> {
    let photos: &[Photo] = if owner { &OWNER } else { &HELPER };
    let steps = stages(owner);
    let mut phase = 0;
    let mut shots = json!({});
    let mut n = 0;
    let mut actions = Actions::default();
    let mut source = None;
    let mut restored = None;
    let mut tick = 0;
    let mut changed = None;
    let mut death = None;
    let mut tool = None;
    let mut old = None;
    let mut bag = None;
    let mut empty = false;
    let mut exited = false;
    let mut pickup = None;
    let mut retry = None;
    let mut confirmed = false;
    let mut reserved = false;
    let mut inputs = Vec::new();
    for (i, r) in frames.iter().enumerate() {
        ensure!(
            r["present"] == i + 1
                && r["size"] == json!([1280, 800])
                && r["dpi"]
                    .as_f64()
                    .is_some_and(|dpi| (0.5..=4.).contains(&dpi))
        );
        if exited {
            shutdown(r)?;
            continue;
        }
        if r["stage"] != steps[phase] {
            phase += 1;
            ensure!(
                i > 0 && phase < steps.len() && r["stage"] == steps[phase],
                "Unexpected stage at {}",
                i + 1
            );
        }
        let stage = steps[phase];
        let a = &r["authority"];
        let b = &r["layout"]["boxes"];
        let event = &r["input"]["virtual"];
        exited = event == "exit";
        if let Some(k) = event.as_str() {
            inputs.push(k);
        }
        if stage == "Focus" {
            ensure!(i == 0 && event == "focus");
        }
        if r["action"] == "Successor" {
            ensure!(!confirmed && owner && stage == "Spawn");
            confirmed = true;
        }
        if r["flow"] == "World" {
            let key = (
                number(r, "generation")?,
                number(r, "source")?,
                number(a, "player")?,
            );
            ensure!(r["connected"] == true && key.1 > 0 && key.2 > 0);
            if owner && phase >= 5 {
                let prev: (u64, u64, u64) = source.context("No first login")?;
                ensure!(key.0 > prev.0 && key.1 != prev.1 && *restored.get_or_insert(key) == key);
            } else {
                ensure!(*source.get_or_insert(key) == key);
            }
            let t = number(a, "tick")?;
            ensure!(t >= tick);
            tick = t;
            let ack = number(a, "ack")?;
            if event == "collect" {
                if stage == "Bag" {
                    ensure!(pickup.replace((t, ack)).is_none());
                } else {
                    ensure!(
                        !owner
                            && stage == "Cooldown"
                            && changed.is_some()
                            && retry.replace((t, ack)).is_none()
                    );
                }
            }
            if a["full"] == true {
                let (request, seq) = retry.context("Warning without a second attempt")?;
                ensure!(t > request && ack > seq && !owner);
            }
            let visible = !a["bag"].is_null();
            ensure!(r["bags"] == usize::from(visible));
            if visible {
                let v = &a["bag"];
                ensure!(!empty && v[0] == 1 && v[2] == 4 && (v[3] == true || a["hp"] == 0));
                let p: [f64; 3] = serde_json::from_value(v[1].clone())?;
                ensure!((p[0] - 28.5).abs() < 0.01 && (p[2] - 32.5).abs() < 0.01);
                ensure!(*bag.get_or_insert_with(|| v[1].clone()) == v[1]);
            } else if bag.is_some() {
                ensure!(matches!(stage, "Empty" | "Finish"));
                empty = true;
            }
            if a["hp"] == 0 {
                ensure!(
                    owner
                        && visible
                        && a["life"] == 1
                        && tool.is_none()
                        && a["death"][0] == "Hypothermia"
                        && a["death"][2] == a["bag"]
                );
                ensure!(
                    a["slots"] == json!([])
                        && r["hand"] == 0
                        && r["capture"] == "Free"
                        && b["hp"].is_null()
                );
                ensure!(*death.get_or_insert_with(|| a["death"].clone()) == a["death"]);
            } else {
                ensure!(a["death"].is_null() && b["successor"].is_null());
                inventory(a, owner)?;
                if owner && a["life"] == 1 {
                    ensure!(death.is_none() && (1..=4).contains(&number(a, "hp")?) && !visible);
                    ensure!(
                        *old.get_or_insert_with(|| a["slots"][0][3].clone()) == a["slots"][0][3]
                    );
                } else {
                    ensure!(a["life"] == if owner { 2 } else { 1 } && a["hp"] == 100);
                    ensure!(
                        *tool.get_or_insert_with(|| a["slots"][0][3].clone()) == a["slots"][0][3]
                    );
                    if owner {
                        ensure!(confirmed && restored.is_some() && visible == (a["revision"] == 0));
                    }
                }
                if a["revision"] == 1 {
                    let (request, seq) = pickup.context("Inventory credit before collection")?;
                    ensure!(t > request && ack > seq);
                    ensure!(if owner { empty } else { phase >= 5 });
                    changed.get_or_insert(t);
                    if owner {
                        ensure!(
                            *old.get_or_insert_with(|| a["slots"][3][3].clone())
                                == a["slots"][3][3]
                        );
                    }
                } else {
                    ensure!(changed.is_none());
                }
            }
            if !owner {
                ensure!(a["life"] == 1 && b["cold"].is_null() && b["public"].is_null());
                if stage == "Cooldown" && event == "collect" {
                    ensure!(tick >= changed.context("No partial pickup")? + 15);
                }
            }
        } else {
            ensure!(matches!(stage, "Focus" | "Join" | "Leave" | "Rejoin") && a.is_null());
        }
        ensure!(
            reserved == r["png"].is_string(),
            "Readback reservation mismatch at {}",
            i + 1
        );
        reserved = photos.get(n).is_some_and(|&(wanted, _, _)| {
            r["png"].is_null()
                && stage == wanted
                && match wanted {
                    "Empty" => empty,
                    "Rejected" => a["full"] == true,
                    _ => true,
                }
        });
        if reserved {
            ensure!(r["ready"] == true && r["input"].is_null());
        }
        if !r["png"].is_null() {
            let &(wanted, name, _) = photos.get(n).context("Unexpected readback")?;
            ensure!(
                r["png"] == name && stage == wanted && r["ready"] == true && r["flow"] == "World"
            );
            ensure!(
                r["near"] == 392
                    && r["columns"] == 49
                    && r["pending"] == 0
                    && number(r, "solid")? > 0
            );
            ensure!(r["rgba"].as_str().is_some_and(|s| s.len() == 64));
            if matches!(wanted, "Death" | "Restored") {
                ensure!(
                    a["hp"] == 0
                        && ["cold", "location", "public", "successor", "home"]
                            .iter()
                            .all(|k| b[*k].is_array())
                );
            } else {
                ensure!(
                    r["capture"] == "Captured"
                        && number(r, "hand")? > 0
                        && b["hp"].is_array()
                        && b["second"].is_array() == owner
                );
                match wanted {
                    "Bag" => ensure!(
                        b["relic"].is_array()
                            && a["bag"][3] == true
                            && a["revision"] == 0
                            && event == "collect"
                    ),
                    "Rejected" => ensure!(
                        a["full"] == true
                            && a["revision"] == 1
                            && a["bag"][3] == true
                            && b["full"].is_array()
                    ),
                    "Empty" => ensure!(empty && a["revision"] == 1 && b["relic"].is_null()),
                    _ => bail!("Unknown checkpoint"),
                }
            }
            shots[name] = json!({"frame":i+1,"tick":tick,"rgba":r["rgba"],"source":r["source"]});
            n += 1;
        } else {
            ensure!(r["rgba"].is_null());
        }
        actions
            .check(r, n, owner)
            .with_context(|| format!("Input at {}", i + 1))?;
    }
    ensure!(
        exited
            && phase + 1 == steps.len()
            && n == photos.len()
            && empty
            && actions.edge == 0
            && actions.expected.is_none()
    );
    ensure!(!reserved && confirmed == owner && retry.is_some() != owner);
    let sequence: &[&str] = if owner {
        &[
            "focus",
            "hover",
            "left-down",
            "left-up",
            "reconnect",
            "hover",
            "left-down",
            "left-up",
            "hover",
            "left-down",
            "left-up",
            "motion",
            "collect",
            "exit",
        ]
    } else {
        &[
            "focus",
            "hover",
            "left-down",
            "left-up",
            "motion",
            "collect",
            "collect",
            "exit",
        ]
    };
    ensure!(inputs == sequence && actions.batches == sequence.len());
    ensure!(tool.is_some() && (!owner || old.is_some() && old != tool));
    Ok(
        json!({"shots":shots,"batches":actions.batches,"frames":frames.len(),"bag":bag,"tool":tool,"prior":old,"changed":changed}),
    )
}

fn bind(bytes: &[u8], shot: &Value) -> Result<Vec<u8>> {
    let rgba = audit::pixels(bytes, [1280, 800])?;
    ensure!(shot["rgba"] == sha256(&rgba), "Image digest mismatch");
    Ok(rgba)
}

fn inspect(run: &Path, r: &Value, role: &str) -> Result<Value> {
    let owner = role == "alice";
    let out = run.join(role).join("out");
    let _pins = pin(&out)?;
    let (rows, events) = review::window_log(&out, r, role, Scenario::Rescue)?;
    let [_, _, frames @ .., end] = rows.as_slice() else {
        bail!("Missing frames")
    };
    let mut info = timeline(frames, owner)?;
    let photos: &[Photo] = if owner { &OWNER } else { &HELPER };
    let names: Vec<_> = photos.iter().map(|p| p.1).collect();
    fields(end, &json!({"readbacks":names,"batches":info["batches"]}))?;
    let mut files = BTreeSet::from(["result.json", "events.jsonl"].map(str::to_owned));
    for name in ["clear", if owner { "dead" } else { "partial" }] {
        ensure!(read(&out.join(name), 0)?.is_empty());
        files.insert(name.to_owned());
    }
    for &(_, name, index) in photos {
        files.insert(name.to_owned());
        let bytes = read(&out.join(name), 8 << 20)?;
        let shot = &mut info["shots"][name];
        let rgba = bind(&bytes, shot).with_context(|| format!("Bind {name}"))?;
        let frame = &frames[number(shot, "frame")? as usize - 1];
        life::check_pixels(index, &rgba, &frame["layout"]["boxes"])
            .with_context(|| format!("Pixel review of {name}"))?;
        shot["png"] = json!(sha256(&bytes));
    }
    utility::fixture::exact(&out, files)?;
    info["events"] = json!(events);
    #[cfg(test)]
    challenge(frames, owner)?;
    Ok(info)
}

pub(super) fn pair(run: &Path, r: &Value) -> Result<Value> {
    let a = inspect(run, &r["alice"], "alice").context("Owner review")?;
    let b = inspect(run, &r["bob"], "bob").context("Helper review")?;
    ensure!(a["bag"] == b["bag"] && a["tool"] != b["tool"] && a["prior"] != b["tool"]);
    let mut hashes = BTreeSet::new();
    for role in [&a, &b] {
        for v in role["shots"]
            .as_object()
            .context("Missing images")?
            .values()
        {
            ensure!(hashes.insert(v["rgba"].as_str().context("Missing image digest")?));
        }
    }
    ensure!(hashes.len() == OWNER.len() + HELPER.len());
    let ta = |name: &str| number(&a["shots"][name], "tick");
    let tb = |name: &str| number(&b["shots"][name], "tick");
    ensure!(ta("death.png")? <= number(&b, "changed")? && tb("full.png")? <= ta("rejoin.png")?);
    ensure!(ta("inherit.png")? < tb("empty.png")? && tb("public.png")? < ta("balance.png")?);
    #[cfg(test)]
    {
        let mut swaps = 0;
        for (role, photos) in [("alice", OWNER.as_slice()), ("bob", HELPER.as_slice())] {
            for &(_, name, _) in photos {
                let bytes = read(&run.join(role).join("out").join(name), 8 << 20)?;
                for data in [&a, &b] {
                    for (other, shot) in data["shots"].as_object().unwrap() {
                        if name != other {
                            ensure!(bind(&bytes, shot).is_err(), "Accepted {name} for {other}");
                            swaps += 1;
                        }
                    }
                }
            }
        }
        ensure!(swaps == 42);
        eprintln!("Rejected {swaps} directed image substitutions by RGBA digest");
    }
    Ok(json!({"alice":a,"bob":b}))
}

#[cfg(test)]
fn challenge(frames: &[Value], owner: bool) -> Result<()> {
    let mut bad = frames.to_vec();
    let at = frames
        .iter()
        .position(|v| v["stage"] == "Bag" && v["png"].is_string())
        .context("No pickup")?;
    let credit = frames
        .iter()
        .position(|v| v["authority"]["revision"] == 1)
        .context("No inventory change")?;
    bad[credit]["authority"]["ack"] = frames[at]["authority"]["ack"].clone();
    ensure!(
        timeline(&bad, owner).is_err(),
        "Accepted stale acknowledgment"
    );
    bad[credit] = frames[credit].clone();
    bad[at - 1]["ready"] = json!(false);
    ensure!(
        timeline(&bad, owner).is_err(),
        "Accepted unready reservation"
    );
    bad[at - 1] = frames[at - 1].clone();
    for (name, field, value) in [
        ("Bag", "input", Value::Null),
        ("Bag", "capture", json!("Free")),
        ("Bag", "bags", json!(0)),
        ("Bag", "authority", Value::Null),
        ("Empty", "pending", json!(1)),
        ("Empty", "png", json!("public.png")),
        ("Empty", "hand", json!(0)),
    ] {
        let i = frames
            .iter()
            .position(|r| r["stage"] == name && r["png"].is_string())
            .context("No checkpoint")?;
        bad[i][field] = value;
        ensure!(
            timeline(&bad, owner).is_err(),
            "Mutation accepted at {name}/{field}"
        );
        bad[i] = frames[i].clone();
    }
    for (stage, k, value) in if owner {
        [
            ("Death", "life", json!(2)),
            ("Restored", "death", json!(null)),
            ("Bag", "revision", json!(1)),
        ]
    } else {
        [
            ("Bag", "life", json!(2)),
            ("Rejected", "full", json!(false)),
            ("Rejected", "revision", json!(0)),
        ]
    } {
        let i = frames
            .iter()
            .position(|r| r["stage"] == stage && r["png"].is_string())
            .context("Missing shot")?;
        bad[i]["authority"][k] = value;
        ensure!(
            timeline(&bad, owner).is_err(),
            "Mutation accepted at {stage}/{k}"
        );
        bad[i] = frames[i].clone();
    }
    Ok(())
}

#[test]
fn account_checks_item_counts_and_the_inherited_tool() -> Result<()> {
    let mut a = json!({"life":2,"revision":1,"slots":[[0,"exa:crowbar",1,"a".repeat(64)],[1,"exa:ration",3,null],[2,"exa:drinking_water",4,null],[3,"exa:crowbar",1,"b".repeat(64)],[8,"exa:bandage",4,null]]});
    inventory(&a, true)?;
    ensure!(inventory(&a, false).is_err());
    for i in 0..5 {
        a["slots"][i][2] = json!(0);
        ensure!(inventory(&a, true).is_err());
        a["slots"][i][2] = json!([1, 3, 4, 1, 4][i]);
    }
    a["slots"][3][3] = Value::Null;
    ensure!(inventory(&a, true).is_err());
    Ok(())
}

#[test]
#[ignore = "Read only the completed pair selected by EXA_R10_RESCUE_ID"]
fn review_captured_rescue() -> Result<()> {
    review::captured(Scenario::Rescue, env::var("EXA_R10_RESCUE_ID")?)
}
