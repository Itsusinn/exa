//! Derive each negative case from the original log and mutate only in memory.
use super::*;

#[test]
#[ignore = "requires a captured station run"]
fn review_captured_station() -> Result<()> {
    use super::super::path;
    let id = std::env::var("EXA_R10_STATION_ID")?;
    validate_id(&id)?;
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    let dir = target.join(format!("r10-native-{id}"));
    let origin = checkpoint::reopen(&id, &dir)?;
    let _run = pin(&dir)?;
    let raw = read(&dir.join("native-station.json"), 1 << 20)?;
    let mut report = records::parse(std::str::from_utf8(&raw)?)?;
    ensure!(report["run"] == path(&dir)? && report["passed"] == true);
    let exe = target.join("debug").join("exa.exe");
    ensure!(report["command"] == json!([path(&exe)?]));
    let build = read(&dir.with_extension("build.json"), 1 << 20)?;
    ensure!(report["build"] == records::parse(std::str::from_utf8(&build)?)?);
    ensure!(report["build"]["artifact"]["executable"] == path(&exe)?);
    // Recompute every frame and image substitution independently of the saved verdict.
    report
        .as_object_mut()
        .context("missing audit")?
        .remove("audit");
    verify(&dir, &origin, &mut report)?;
    ensure!(serde_json::to_vec_pretty(&report)? == raw);
    let out = dir.join("out");
    let _out = directory(&out)?;
    let log = read(&out.join("events.jsonl"), 128 << 20)?;
    let result = read(&out.join("result.json"), 8192)?;
    counterexamples(
        &log,
        &records::parse(std::str::from_utf8(&result)?)?,
        &report,
    )
}

fn counterexamples(events: &[u8], result: &Value, report: &Value) -> Result<()> {
    let mut offset = 0;
    let mut shots = 0;
    let mut stops = 0;
    let mut progress = 0;
    let mut inputs = std::collections::BTreeSet::new();
    for line in events.split_inclusive(|&b| b == b'\n') {
        let row = records::parse(std::str::from_utf8(line)?)?;
        let f = &row["data"];
        let mut changes = Vec::new();
        if let Some(kind) = f["virtual"].as_str() {
            if inputs.insert(kind.to_owned()) {
                changes.push(("/after_present", json!(0)));
                match kind {
                    "walk" => changes.push(("/goal/0", json!(0))),
                    "left-down" => changes.push(("/pixel/0", json!(-1))),
                    "motion" => changes.push(("/pitch", json!(4))),
                    _ => {}
                }
            }
        }
        if f["readback"] == true {
            shots += 1;
            changes.push(("/present", json!(0)));
            changes.push(("/authority/slots/0/2", json!(0)));
            match f["stage"].as_str() {
                Some("Preview") => changes.push(("/authority/preview/faces", json!(255))),
                Some("Reopened") => {
                    changes.push(("/authority/inventory", json!(30)));
                    changes.push(("/authority/hammer_sha256", json!("0".repeat(64))));
                    changes.push(("/authority/devices/6/faces", json!(0)));
                }
                Some("Progress") => changes.push(("/authority/craft/event", json!("Completed"))),
                _ => {}
            }
        }
        if f["authority"]["craft"]["event"] == "Started"
            && f["authority"]["slots"].is_array()
            && f["job"].as_u64().is_some_and(|j| j > progress)
        {
            progress = number(f, "job")?;
            changes.push(("/authority/inventory", json!(progress)));
        }
        if f["lock_released"] == true {
            stops += 1;
            changes.push(("/lock_released", json!(false)));
        }
        for (path, value) in changes {
            let mut changed = row.clone();
            let field = changed["data"]
                .pointer_mut(path)
                .context("missing mutation target")?;
            ensure!(*field != value);
            *field = value;
            let mut wrong = Vec::with_capacity(events.len() + 128);
            wrong.extend_from_slice(&events[..offset]);
            serde_json::to_writer(&mut wrong, &changed)?;
            wrong.push(b'\n');
            wrong.extend_from_slice(&events[offset + line.len()..]);
            ensure!(
                route::timeline(&wrong, result, report).is_err(),
                "mutation accepted at {path}"
            );
        }
        offset += line.len();
    }
    ensure!(shots == 15 && stops == 2 && progress == 15 && inputs.contains("walk"));
    Ok(())
}
