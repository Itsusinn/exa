//! Reopen a completed run under the original source lock. Never edit the capture.
use super::super::super::path;
use super::*;

fn source() -> Result<(i64, PathBuf, Origin)> {
    let id = env::var("EXA_R10_OPERATION_ID")?;
    let n = super::super::run(&id)?;
    let dir = target().join(format!("r10-native-{id}"));
    let origin = Origin::open(
        n,
        &env::var("EXA_STATION_RUN")?,
        &env::var("EXA_STATION_REPORT_SHA256")?,
    )?;
    Ok((n, dir, origin))
}

fn report(dir: &Path) -> Result<Value> {
    let raw = read(&dir.join("native-operation.json"), 1 << 20)?;
    let report = records::parse(std::str::from_utf8(&raw)?)?;
    let exe = target().join("debug").join("exa.exe");
    ensure!(report["run"] == path(dir)? && report["command"] == json!([path(&exe)?]));
    let build = read(&dir.with_extension("build.json"), 1 << 20)?;
    ensure!(report["build"] == records::parse(std::str::from_utf8(&build)?)?);
    ensure!(report["build"]["artifact"]["executable"] == path(&exe)?);
    Ok(report)
}

fn accepted(dir: &Path, origin: &Origin) -> Result<Value> {
    let mut current = report(dir)?;
    ensure!(current["passed"] == true);
    let original = current.clone();
    current
        .as_object_mut()
        .context("Missing verdict")?
        .remove("audit");
    verify(dir, origin, &mut current)?;
    ensure!(
        original == current,
        "Independent review disagrees with recorded evidence"
    );
    Ok(current)
}

#[test]
#[ignore = "Requires an accepted operation window and its unchanged construction source"]
fn review_captured_operation() -> Result<()> {
    let (_, dir, origin) = source()?;
    let _pin = pin(&dir)?;
    let report = accepted(&dir, &origin)?;
    let out = dir.join("out");
    let _out = directory(&out)?;
    let events = read(&out.join("events.jsonl"), 128 << 20)?;
    let rows = read(&out.join("timeline.jsonl"), 2 << 20)?;
    let raw = read(&out.join("result.json"), 8192)?;
    let result = records::parse(std::str::from_utf8(&raw)?)?;
    negative(&events, &rows, &result, &report, &origin)?;
    origin.unchanged()
}

#[test]
#[ignore = "Requires a verified capture with inline valve and removal feedback"]
fn review_operation_feedback() -> Result<()> {
    let (_, dir, origin) = source()?;
    let _pin = pin(&dir)?;
    let report = accepted(&dir, &origin)?;
    let out = dir.join("out");
    let _out = directory(&out)?;
    let events = read(&out.join("events.jsonl"), 128 << 20)?;
    let mut seen = BTreeSet::new();
    for line in events.split_inclusive(|&b| b == b'\n') {
        let event = records::parse(std::str::from_utf8(line)?)?;
        let frame = &event["data"];
        let Some(name) = frame["png"].as_str() else {
            continue;
        };
        let (text, selected) = match name {
            "closed-valve.png" => ("当前 全关", true),
            "protected.png" => ("设备中仍有物料，不能拆除。", false),
            _ => continue,
        };
        ensure!(seen.insert(name.to_owned()));
        ensure!(frame["present"] == report["audit"]["shots"][name]["present"]);
        let mut labels = frame["visible"]
            .as_array()
            .context("No visible labels")?
            .iter()
            .filter(|row| row["text"] == text);
        let label = labels
            .next()
            .context("Missing current opening or removal warning")?;
        ensure!(labels.next().is_none());
        let [x, y, r, b] = bounds::label(label)?;
        ensure!(b - y >= 18. && r - x >= if selected { 76. } else { 210. });
        let mut rgba = audit::pixels(&read(&out.join(name), 8 << 20)?, SIZE)?;
        bind(&rgba, &report["audit"]["shots"][name])?;
        let check = |pixels: &[u8]| -> Result<()> {
            for half in [[x, y, (x + r) * 0.5, b], [(x + r) * 0.5, y, r, b]] {
                let area = json!(half);
                let count = bounds::region(pixels, &area)?
                    .flatten()
                    .filter(|&&[r, g, b, _]| {
                        if selected {
                            g >= 150 && g > r.saturating_add(32) && b > r.saturating_add(12)
                        } else {
                            r >= 190 && r > g.saturating_add(56) && g > b
                        }
                    })
                    .count();
                ensure!(
                    count > 50,
                    "Missing status strokes in {name} at {half:?}: {count}"
                );
            }
            Ok(())
        };
        check(&rgba)?;
        for row in rgba
            .chunks_exact_mut(SIZE[0] as usize * 4)
            .take(b.ceil() as usize)
            .skip(y as usize)
        {
            row[x as usize * 4..((x + r) * 0.5).ceil() as usize * 4].fill(0);
        }
        ensure!(check(&rgba).is_err(), "Accepted a missing status prefix");
    }
    ensure!(seen.len() == 2);
    origin.unchanged()
}

fn negative(
    events: &[u8],
    rows: &[u8],
    result: &Value,
    report: &Value,
    origin: &Origin,
) -> Result<()> {
    let mut offset = 0;
    let mut checked = BTreeSet::new();
    for line in events.split_inclusive(|&b| b == b'\n') {
        let mut row = records::parse(std::str::from_utf8(line)?)?;
        let f = &mut row["data"];
        let edit = if f["virtual"] == "left-down" {
            Some(("/pixel/0", json!(0)))
        } else if f["virtual"] == "walk" {
            Some(("/goal/0", json!(0)))
        } else if f["action"] == "Inspection"
            && f["after_status"][2].is_null()
            && f["after_status"].is_array()
        {
            Some(("/after_status/1", json!(100)))
        } else if f["png"] == "wire-cut.png" {
            Some(("/authority/faces/11", json!(34)))
        } else if f["png"] == "protected.png" {
            Some(("/authority/protected", json!(false)))
        } else if f["action"] == "Items" {
            Some(("/action", json!("None")))
        } else if f["lock_released"] == true {
            Some(("/lock_released", json!(false)))
        } else if f["mark"] == "reopened" {
            Some(("/source", json!(1)))
        } else {
            None
        };
        if let Some((key, bad)) = edit {
            if checked.insert(key) {
                let field = f.pointer_mut(key).context("Missing negative test field")?;
                ensure!(*field != bad);
                *field = bad;
                let mut altered = events.to_vec();
                let replacement = serde_json::to_vec(&row)?;
                altered.splice(offset..offset + line.len() - 1, replacement);
                ensure!(
                    trace::replay(&altered, rows, result, report, origin).is_err(),
                    "Accepted change at {key}"
                );
            }
        }
        offset += line.len();
    }
    ensure!(checked.len() == 8);
    let first = rows
        .iter()
        .position(|b| *b == b'\n')
        .context("Empty timeline")?;
    ensure!(trace::replay(events, &rows[first + 1..], result, report, origin).is_err());
    println!("Rejected 8 event mutations and a missing checkpoint");
    Ok(())
}

#[test]
#[ignore = "Read-only diagnosis of a rejected report, never treated as acceptance"]
fn diagnose_rejected_capture() -> Result<()> {
    let (_, dir, origin) = source()?;
    let _pins = pin(&dir)?;
    let mut failed = report(&dir)?;
    ensure!(failed["passed"] == false && failed["exit"] == 0 && failed["window_exit"] == 0);
    verify(&dir, &origin, &mut failed)?;
    println!("Recomputed swaps: {}", failed["audit"]["swaps"]);
    ensure!(failed["passed"] == false);
    Ok(())
}
use std::{fmt::Write, fs};

#[test]
#[ignore = "Requires a verified operation window and an unused audit directory"]
fn export_stopped_operation() -> Result<()> {
    let (n, dir, origin) = source()?;
    let _pins = pin(&dir)?;
    let report = accepted(&dir, &origin)?;
    let user = dir.join("user");
    let files = origin.stopped(&user, "client.uuid")?;
    ensure!(hashes(&files) == report["audit"]["disk"]["sha256"]);
    let timeline = read(&dir.join("out/timeline.jsonl"), 2 << 20)?;
    ensure!(sha256(&timeline) == report["sha256"]["timeline.jsonl"]);
    let parent = target().join("r6-f1b-validation");
    if !parent.try_exists()? {
        fs::create_dir(&parent)?;
    }
    let _parent = pin(&parent)?;
    let run = parent.join(format!("run-{n}"));
    fs::create_dir(&run)?;
    let _run = directory(&run)?;
    let save = run.join("survival");
    let started = run.join("started");
    let mut held = Vec::new();
    for folder in [&save, &started] {
        fs::create_dir(folder)?;
        held.push(directory(folder)?);
    }
    for (kind, _) in super::super::archive::KINDS {
        let folder = save.join(format!("world3d.{kind}"));
        fs::create_dir(&folder)?;
        held.push(directory(&folder)?);
    }
    let mut manifest = String::new();
    let mut exported = files.clone();
    let identity = exported
        .remove(Path::new("client.uuid"))
        .context("Missing identity")?;
    exported.insert("1.uuid".into(), identity);
    for key in ["1.uuid.lock", "world3d.bin.lock"] {
        exported.insert(key.into(), Vec::new());
    }
    ensure!(exported.len() == 13);
    for (rel, data) in exported {
        let path = save.join(rel);
        create(&path, &data)?;
        writeln!(
            manifest,
            "{} {} {}",
            sha256(&data),
            data.len(),
            path.display()
        )?;
    }
    ensure!(origin.stopped(&save, "1.uuid")? == files);
    create(&run.join("copied.log"), manifest.as_bytes())?;
    create(&started.join("timeline.jsonl"), &timeline)?;
    ensure!(read(&started.join("timeline.jsonl"), 2 << 20)? == timeline);
    ensure!(origin.stopped(&user, "client.uuid")? == files);
    origin.unchanged()?;
    create(&run.join("verified.txt"), format!("{n}\n").as_bytes())
}
