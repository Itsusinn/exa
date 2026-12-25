//! Reconstruct the ordered GPU uploads from the two fixed checkpoints.
use super::*;
use records::{fields, number};
use std::collections::BTreeSet;

fn workload(g: &Value, prev: u64, n: u64) -> Result<()> {
    let calls = match n {
        0 => 0,
        1024 | 1025 => 3,
        1026 | 99_999 | 100_000 => 4,
        _ => bail!("Unexpected ground count"),
    };
    let (writes, removed, released) = match (prev, n) {
        (a, b) if a == b => (0, 0, 0),
        (0, b) => (b, 0, 0),
        (1026, 1025) => (0, 1, 1),
        (1025, 1024) => (1024, 0, 3),
        (100_000, 99_999) => (1, 1, 0),
        (99_999, 0) => (0, 0, 4),
        (1024, 0) => (0, 0, 3),
        _ => bail!("Invalid transition {prev} to {n}"),
    };
    fields(
        g,
        &json!({"count":n,"drawn":n,"calls":calls,"batches":calls,
        "groups":if n==1024 {0}else{calls},"singles":if n==1024 {1024}else{0},
        "writes":writes,"bytes":writes*20,"removed":removed,"released":released}),
    )
}

fn view(f: &Value, owner: bool, wide: bool, total: u64) -> Result<[f64; 2]> {
    let [x, y, z]: [f64; 3] = serde_json::from_value(f["position"].clone())?;
    ensure!(x == if owner { 16. } else { 19. } && z == 20. && (7.0..7.01).contains(&y));
    let (eye, yaw, pitch): ([f64; 3], f64, f64) = serde_json::from_value(f["camera"].clone())?;
    ensure!(
        (eye[0] - x).abs() < 0.01
            && (eye[2] - z).abs() < 0.01
            && (1.0..2.0).contains(&(eye[1] - y))
    );
    let point = if !wide {
        [16.24, 7.46, 19.]
    } else if total == 1026 {
        [33., 8.5, 6.1]
    } else {
        [32., 8.5, 18.]
    };
    let dx = point[0] - eye[0];
    let dz = eye[2] - point[2];
    let aim = dx.atan2(dz);
    let elevation = (point[1] - eye[1]).atan2(dx.hypot(dz));
    if f["action"].get("motion").is_some() {
        let [mx, my]: [f64; 2] = serde_json::from_value(f["action"]["motion"].clone())?;
        let target: [f64; 3] = serde_json::from_value(f["action"]["target"].clone())?;
        ensure!((0..3).all(|i| (target[i] - point[i]).abs() < 1e-5));
        ensure!(
            (yaw + mx * 0.0025 - aim).abs() < 1e-5
                && (pitch - my * 0.0025 - elevation).abs() < 1e-5
        );
    } else {
        ensure!((yaw - aim).cos() > 0.99999999 && (pitch - elevation).abs() < 1e-5);
    }
    Ok([yaw, pitch])
}

fn check_ring(r: &Value) -> Result<bool> {
    let mask = u32::try_from(number(r, "mask")?)?;
    let wall = number(r, "wall")?;
    let current = number(r, "current")?;
    let ready = r["ready"].as_bool().context("Missing guard status")?;
    // The fixed world never moves or edits terrain. No selected guard tile can be stale.
    ensure!(current == 49 + u64::from(mask.count_ones()));
    ensure!((mask & (1 << 27) != 0) == (wall > 0) && wall.is_multiple_of(3));
    ensure!(ready == (current == 81));
    Ok(ready)
}

fn stream(rows: &[Value], total: u64, owner: bool) -> Result<Value> {
    let mut photos = if total == 1026 {
        vec!["before.png", "after.png", "inline.png"]
    } else {
        vec!["before.png", "after.png"]
    };
    let close = photos.len();
    photos.extend(["overview.png", "rejoin.png"]);
    let mut shots = json!({});
    let mut transitions = Vec::new();
    let mut expected = "Login";
    let mut idx = 0;
    let mut prev = 0;
    let mut left = total;
    let mut connection = None;
    let mut first = None;
    for (i, f) in rows.iter().enumerate() {
        let k = i + 1;
        let action = f.get("action").context("Missing input record")?;
        let n = number(&f["ground"], "count")?;
        let wide = idx >= close;
        let stage = f["stage"].as_str().context("Missing stage")?;
        ensure!(
            stage == expected,
            "Frame {k} expected {expected}, received {stage}"
        );
        ensure!(n <= total);
        let current = if matches!(stage, "Drain" | "Restart" | "Barrier") {
            idx.checked_sub(1).context("Early barrier")?
        } else {
            idx
        };
        let label = match current.cmp(&close) {
            std::cmp::Ordering::Less => "Near",
            std::cmp::Ordering::Equal => "Overview",
            std::cmp::Ordering::Greater => "Rejoin",
        };
        fields(f, &json!({"present":k,"size":[1280,800],"view":label}))?;
        workload(&f["ground"], prev, n).with_context(|| format!("Workload at frame {k}"))?;
        if prev != n {
            transitions
                .push(json!({"frame":k,"from":prev,"to":n,"tick":f["tick"],"gpu":f["ground"]}));
        }
        prev = n;
        if stage != "Photo" {
            fields(f, &json!({"png":null,"rgba_sha256":null}))?;
        }
        let in_world = !matches!(stage, "Login" | "Drain" | "Restart" | "Done")
            || stage == "Login" && !action.is_null();
        let complete = if in_world {
            let source = (
                number(f, "generation")?,
                number(f, "source")?,
                number(f, "player")?,
            );
            ensure!(source.2 > 0 && number(f, "tick")? > 0 && number(f, "solid")? > 0);
            ensure!(*connection.get_or_insert(source) == source);
            if let Some((generation, old)) = first {
                ensure!(source.0 > generation && source.1 != old);
            }
            fields(
                f,
                &json!({"flow":"World","connected":true,"columns":49,"near":392,"pending":0,
                "materials":true,"capture":if stage=="Login" {"Free"}else{"Captured"},
                "inventory":if owner && label!="Rejoin" {total-n}else{0}}),
            )?;
            if stage != "Removal" {
                ensure!(n == left);
            }
            view(
                f,
                owner,
                label != "Near" || action.get("motion").is_some() && wide,
                total,
            )?;
            check_ring(&f["ring"]).with_context(|| format!("Guard at presentation {k}"))?
        } else {
            false
        };
        match stage {
            "Login" => {
                ensure!(n == left || n == 0);
                if !action.is_null() {
                    ensure!(
                        action["focus_left"] == true
                            && action["motion"].is_array()
                            && action.as_object().unwrap().len() == 3
                    );
                    expected = if label == "Rejoin" { "Guard" } else { "Photo" };
                }
            }
            "Guard" => {
                ensure!(label == "Rejoin" && action.is_null());
                if complete {
                    expected = "Photo";
                }
            }
            "Photo" => {
                ensure!(label != "Rejoin" || complete);
                let name = photos.get(idx).context("Extra image")?;
                ensure!(f["png"] == *name && action.is_null() && f["rgba_sha256"].is_string());
                shots[*name] = json!({"frame":k,"tick":f["tick"],"rgba":f["rgba_sha256"],"source":f["source"],"count":n,"ring":f["ring"]});
                idx += 1;
                expected = if !owner && idx < close {
                    "Removal"
                } else {
                    "Barrier"
                };
            }
            "Barrier" if action.is_null() => {}
            "Barrier" if idx < close => {
                ensure!(owner && *action == json!({"key":"G","press_release":true}));
                expected = "Removal";
            }
            "Barrier" if idx == close => {
                ensure!(action["motion"].is_array() && action.as_object().unwrap().len() == 2);
                expected = "Photo";
            }
            "Barrier" if idx == close + 1 => {
                ensure!(*action == json!({"disconnect":true}));
                expected = "Drain";
            }
            "Drain" => {
                ensure!(
                    action.is_null() && n == 0 && (f["flow"] == "Stopping" || f["flow"] == "Home")
                );
                fields(
                    f,
                    &json!({"source":null,"connected":false,"camera":null,"capture":"Free","player":0}),
                )?;
                if f["flow"] == "Home" {
                    ensure!(n == 0 && f["connected"] == false && f["source"].is_null());
                    expected = "Restart";
                    let (generation, old, _) = connection.take().context("Missing connection")?;
                    first = Some((generation, old));
                }
            }
            "Restart" => {
                ensure!(n == 0 && f["flow"] == "Home" && f["connected"] == false);
                if !action.is_null() {
                    ensure!(*action == json!({"reconnect":true}));
                    expected = "Login";
                }
            }
            "Removal" => {
                ensure!(action.is_null() && (n == left || n + 1 == left));
                if n != left {
                    left = n;
                    expected = "Photo";
                }
            }
            "Barrier" => {
                ensure!(*action == json!({"exit":true}));
                expected = "Done";
            }
            "Done" => {
                ensure!(action.is_null() && n == 0);
                fields(
                    f,
                    &json!({"flow":"Stopping","source":null,"connected":false,"camera":null,"capture":"Free","player":0}),
                )?;
            }
            _ => bail!("Unexpected stage at frame {k}"),
        }
    }
    ensure!(
        expected == "Done"
            && idx == photos.len()
            && first.is_some()
            && transitions.len() == close + 2 + usize::from(prev == 0)
    );
    Ok(json!({"shots":shots,"readbacks":photos,"transitions":transitions,"frames":rows.len()}))
}

pub(super) fn window_log(
    out: &Path,
    r: &Value,
    role: &str,
    scenario: Scenario,
) -> Result<(Vec<Value>, String)> {
    let pid = number(r, "pid")?;
    ensure!(pid > 0 && pid <= u32::MAX as u64);
    fields(
        r,
        &json!({"window_pid":pid,"role":role,"profile":scenario.profile(),"exit":0,"window_exit":0,"passed":true,"timeout":false}),
    )?;
    let data = read(&out.join("events.jsonl"), 64 << 20)?;
    ensure!(data.ends_with(b"\n"));
    let mut rows = Vec::new();
    let mut us = 0;
    for line in std::str::from_utf8(&data)?.lines() {
        ensure!(line.len() <= 8192 && rows.len() < 20000);
        let mut event = records::parse(line)?;
        let current = number(&event, "us")?;
        ensure!((us..90_000_000).contains(&current));
        us = current;
        let f = event["data"].take();
        if f.as_object().is_some_and(|m| m.len() == 1)
            && (f["os_focus"].is_boolean()
                || f["os_dpi"].is_number()
                || serde_json::from_value::<[u32; 2]>(f["os_size"].clone()).is_ok())
        {
            continue;
        }
        rows.push(f);
    }
    let [start, device, frames @ .., end] = rows.as_slice() else {
        bail!("Missing session records")
    };
    fields(
        start,
        &json!({"pid":pid,"desktop":r["desktop"],"input":"virtual"}),
    )?;
    fields(
        device,
        &json!({"adapter":ADAPTER,"backend":"Vulkan","kind":"DiscreteGpu"}),
    )?;
    fields(
        end,
        &json!({"passed":true,"desktop":r["desktop"],"presented":frames.len(),"controller":"Exited",
        "system_input":false,"scanout_verified":false,"profile":scenario.profile(),"owner":role=="alice"}),
    )?;
    ensure!(number(end, "elapsed_ms")? <= us / 1000);
    let result = read(&out.join("result.json"), 8192)?;
    ensure!(records::parse(std::str::from_utf8(&result)?)? == *end);
    Ok((rows, sha256(&data)))
}

fn inspect(run: &Path, r: &Value, total: u64, role: &str) -> Result<Value> {
    let out = run.join(role).join("out");
    let _pins = pin(&out)?;
    let owner = role == "alice";
    let (rows, events) = window_log(&out, r, role, Scenario::Drops)?;
    let [_, _, frames @ .., end] = rows.as_slice() else {
        bail!("Missing session")
    };
    let mut info = stream(frames, total, owner)?;
    #[cfg(test)]
    challenge(frames, total, owner)?;
    fields(
        end,
        &json!({"readbacks":info["readbacks"],"count":total,"picks":if !owner {0}else if total==1026 {2}else{1}}),
    )?;
    let mut hashes = BTreeSet::new();
    let mut files = BTreeSet::from(["events.jsonl", "result.json", "offline"].map(str::to_owned));
    for (name, shot) in info["shots"].as_object_mut().unwrap() {
        let marker = format!("{name}.ready");
        ensure!(read(&out.join(&marker), 0)?.is_empty());
        files.extend([marker, name.clone()]);
        let bytes = read(&out.join(name), 8 << 20)?;
        let rgba = audit::pixels(&bytes, [1280, 800])?;
        #[cfg(test)]
        {
            pixels::inspect(&rgba, name, owner, total).with_context(|| format!("Image {name}"))?;
            if !matches!(name.as_str(), "overview.png" | "rejoin.png") {
                for other in ["before.png", "after.png", "inline.png"] {
                    if other != name && (other != "inline.png" || total == 1026) {
                        ensure!(
                            pixels::inspect(&rgba, other, owner, total).is_err(),
                            "Accepted {name} for {other}"
                        );
                    }
                }
            }
        }
        let digest = sha256(&rgba);
        ensure!(shot["rgba"] == digest && hashes.insert(digest));
        shot["png"] = json!(sha256(&bytes));
    }
    ensure!(read(&out.join("offline"), 0)?.is_empty());
    utility::fixture::exact(&out, files)?;
    info["events"] = json!(events);
    Ok(info)
}

#[cfg(test)]
fn challenge(frames: &[Value], total: u64, owner: bool) -> Result<()> {
    let mut bad = frames.to_vec();
    for (key, value, stage) in [
        ("action", json!({"key":"G","press_release":true}), "Photo"),
        ("size", json!([1902, 1008]), "Login"),
        ("png", json!("overview.png"), "Photo"),
        ("inventory", json!(3), "Photo"),
        ("ground", json!({"count":0}), "Photo"),
        (
            "ring",
            json!({"current":81,"mask":u32::MAX,"wall":0,"ready":true}),
            "Guard",
        ),
        ("action", json!({"disconnect":true}), "Guard"),
        ("source", json!(1), "Drain"),
        ("action", json!({"reconnect":true}), "Removal"),
        ("stage", json!("Barrier"), "Restart"),
    ] {
        let i = frames
            .iter()
            .position(|f| f["stage"] == stage)
            .context("Missing test stage")?;
        bad[i][key] = value;
        ensure!(
            stream(&bad, total, owner).is_err(),
            "Accepted {stage} with forged {key}"
        );
        bad[i] = frames[i].clone();
    }
    let i = frames
        .iter()
        .position(|f| f["stage"] == "Photo" && f["view"] == "Rejoin")
        .context("No rejoin")?;
    let partial = json!({"current":80,"mask":u32::MAX ^ (1u32<<27),"wall":0,"ready":false});
    ensure!(!check_ring(&partial)?);
    for index in [i - 1, i] {
        bad[index]["ring"] = partial.clone();
        ensure!(
            stream(&bad, total, owner).is_err(),
            "Accepted incomplete guard"
        );
        bad[index] = frames[index].clone();
    }
    bad[i]["source"] = frames.iter().find(|f| f["stage"] == "Photo").unwrap()["source"].clone();
    ensure!(stream(&bad, total, owner).is_err());
    Ok(())
}

#[test]
fn guard_requires_an_independent_count_and_visible_wall() -> Result<()> {
    let r = json!({"current":81,"mask":u32::MAX,"wall":36,"ready":true});
    assert!(check_ring(&r)?);
    for (key, v) in [
        ("mask", json!(0)),
        ("wall", json!(0)),
        ("wall", json!(35)),
        ("current", json!(80)),
        ("ready", json!(false)),
    ] {
        let mut bad = r.clone();
        bad[key] = v;
        assert!(check_ring(&bad).is_err());
    }
    Ok(())
}

#[test]
#[ignore = "Read one completed pair under target without rewriting either result"]
fn review_captured_drops() -> Result<()> {
    captured(Scenario::Drops, env::var("EXA_R10_DROPS_ID")?)
}

#[cfg(test)]
pub(super) fn captured(scenario: Scenario, id: String) -> Result<()> {
    utility::validate_id(&id)?;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let run = repo.join("target").join(format!("r10-native-{id}"));
    let _pins = pin(&run)?;
    let r = records::parse(std::str::from_utf8(&read(
        &run.join(format!("{}.json", scenario.mode())),
        1 << 20,
    )?)?)?;
    fields(&r, &json!({"profile":scenario.profile(),"run":id}))?;
    let src = String::from_utf8(read(&run.join("source"), 19)?)?;
    ensure!(r["source"] == src);
    let (_, world) = paths(&[id, src], &repo.join("target"), scenario)?;
    ensure!(r["after"] == server::stopped(&world, &run, &r["before"], scenario)?);
    for role in ROLES {
        let _dir = directory(&run.join(role))?;
        ensure!(
            r[role]
                == records::parse(std::str::from_utf8(&read(
                    &run.join(role).join("window.json"),
                    65536
                )?)?)?
        );
    }
    let rebuilt = scenario.audit(&run, &r)?;
    if r["passed"] == true {
        ensure!(rebuilt == r["audit"]);
    } else {
        bail!("Reconstruction completed for a failed run; original failure stands");
    }
    Ok(())
}

pub(super) fn participants(r: &Value) -> Result<()> {
    ensure!(r["alice"]["desktop"] != r["bob"]["desktop"]);
    let pids = BTreeSet::from([
        number(r, "server_pid")?,
        number(&r["alice"], "pid")?,
        number(&r["bob"], "pid")?,
    ]);
    ensure!(pids.len() == 3 && !pids.contains(&0));
    Ok(())
}

pub(super) fn pair(run: &Path, r: &Value) -> Result<Value> {
    let total = number(&r["before"], "count")?;
    ensure!(matches!(total, 1026 | 100_000));
    let mut out = json!({});
    for role in ROLES {
        out[role] =
            inspect(run, &r[role], total, role).with_context(|| format!("Review {role}"))?;
    }
    for (name, shot) in out["alice"]["shots"].as_object().unwrap() {
        ensure!(shot["rgba"] != out["bob"]["shots"][name]["rgba"]);
    }
    Ok(out)
}
