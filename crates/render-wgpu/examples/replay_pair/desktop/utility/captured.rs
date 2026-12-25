//! Use authorized captures only. Each negative case starts with a new in-memory copy of the log.
use super::*;
use fixture::read;

#[test]
#[ignore = "requires a captured utility run"]
fn review_captured_utility() -> Result<()> {
    use super::super::path;
    let id = std::env::var("EXA_R10_UTILITY_ID")?;
    archive::uuid(&id)?;
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    let dir = target.join(format!("r10-native-{id}"));
    let origin = fixture::reopen(&id, &dir)?;
    let _run = fixture::pin(&dir)?;
    let raw = read(&dir.join("native-utility.json"), 1 << 20)?;
    let mut report = records::parse(std::str::from_utf8(&raw)?)?;
    ensure!(report["run"] == path(&dir)? && report["passed"] == true);
    let exe = target.join("debug").join("exa.exe");
    ensure!(report["command"] == json!([path(&exe)?]));
    let build = read(&dir.with_extension("build.json"), 1 << 20)?;
    ensure!(report["build"] == records::parse(std::str::from_utf8(&build)?)?);
    ensure!(report["build"]["artifact"]["executable"] == path(&exe)?);
    // Replay each frame and evaluate originals and substitutions independently of the report.
    report
        .as_object_mut()
        .context("missing audit")?
        .remove("audit");
    verify(&dir, &origin, &mut report)?;
    verify_report(&report, &raw)?;
    let out = dir.join("out");
    let log = read(&out.join("events.jsonl"), 64 << 20)?;
    let result = read(&out.join("result.json"), 8192)?;
    counterexamples(
        &log,
        &records::parse(std::str::from_utf8(&result)?)?,
        &report,
    )
}

fn verify_report(rebuilt: &Value, original: &[u8]) -> Result<()> {
    ensure!(
        serde_json::to_vec_pretty(rebuilt)? == original,
        "capture, locks or disk hashes differ from original report"
    );
    Ok(())
}

#[test]
fn rejects_tampered_report_and_changed_archive() -> Result<()> {
    let disk = json!({"locks_released":true,"manifest_bytes":1024,"sha256":{
        "players":sha256(b"player archive"),"world3d.bin":sha256(b"manifest"),"regions":{"r":sha256(b"chunk")}}});
    let report = json!({"audit":{"disk":disk}});
    let raw = serde_json::to_vec_pretty(&report)?;
    verify_report(&report, &raw)?;
    for (path, value) in [
        ("/locks_released", json!(false)),
        ("/manifest_bytes", json!(1023)),
        ("/sha256/players", json!(sha256(b"modified"))),
        ("/sha256/regions/r", json!(sha256(b"foreign generation"))),
    ] {
        let mut changed = report.clone();
        *changed["audit"]["disk"].pointer_mut(path).unwrap() = value;
        assert!(verify_report(&changed, &raw).is_err());
        assert!(verify_report(&report, &serde_json::to_vec_pretty(&changed)?).is_err());
    }
    Ok(())
}

fn counterexamples(events: &[u8], result: &Value, report: &Value) -> Result<()> {
    let mut changes = vec![
        ("Fuel", "/utility/selected", json!(1)),
        ("Loaded", "/authority/coal", json!(2)),
        (
            "Shortage",
            "/authority/devices/2/reading/status",
            json!("净水中"),
        ),
        ("Rejected", "/authority/status/request_id", json!(3)),
        ("Produced", "/authority/devices/2/stock", json!(5)),
        ("Claimed", "/authority/water", json!(6)),
        ("Discard", "/utility/confirmation", Value::Null),
        ("Drain", "/utility/ticket_same", json!(false)),
        (
            "Details",
            "/authority/devices/3/internal_energy_j",
            json!(0),
        ),
        ("Reopen", "/authority/source", json!(1)),
        (
            "Reserve",
            "/authority/status",
            json!({"id":4,"request_id":8,"success":true}),
        ),
    ];
    let mut offset = 0;
    let mut cancels = 0;
    let mut stops = 0;
    let mut requests = 0;
    let mut paged = false;
    let mut pages = 0;
    let mut activations = 0;
    let mut in_details = false;
    let mut detail_scroll = false;
    for line in events.split_inclusive(|&b| b == b'\n') {
        let row = records::parse(std::str::from_utf8(line)?)?;
        let f = &row["data"];
        let mut substitutions = vec![];
        if f.get("present").is_some() {
            in_details = f["stage"] == "Details";
        }
        if in_details && f["key"] == "PageDown" {
            detail_scroll = true;
        }
        if detail_scroll && f["png"] == "details.png" {
            for path in ["/layout/boxes/moles/0", "/layout/boxes/energy/0"] {
                let x = f
                    .pointer(path)
                    .and_then(Value::as_f64)
                    .context("missing detail bounds")?;
                substitutions.push((path, json!(x + 0.125)));
            }
            substitutions.push(("/utility/ticket_same", json!(false)));
        }
        if f["key"] == "Enter" {
            activations += 1;
            substitutions.push(("/key", json!("PageDown")));
        }
        if matches!(f["stage"].as_str(), Some("Two" | "Three")) {
            substitutions.push(("/utility/amount", json!(4)));
            substitutions.push(("/authority/status/request_id", json!(4)));
            if f["action"] == "Inspection" {
                substitutions.push(("/action", json!("None")));
            }
        }
        if f["png"] == "shortage.png" {
            paged = f["layout"]["boxes"].get("64 份").is_none();
        }
        if f["stage"] == "MaxPage" {
            pages += 1;
        }
        if matches!(f["stage"].as_str(), Some("MaxPage" | "MaxTop")) {
            substitutions.push(("/stage", json!("Max")));
            substitutions.push(("/utility/inspection", json!(1)));
            substitutions.push(("/authority/status/request_id", json!(3)));
            substitutions.push(("/authority/devices/2/stock", json!(1)));
            let wrong = if f["utility"]["amount"].is_null() {
                json!(1)
            } else {
                Value::Null
            };
            substitutions.push(("/utility/amount", wrong));
        }
        if f["readback"] == true {
            if let Some(i) = changes.iter().position(|(s, _, _)| f["stage"] == *s) {
                let (_, path, value) = changes.remove(i);
                substitutions.push((path, value));
            }
            substitutions.push(("/present", json!(0)));
        }
        if f.get("after_status").is_some() {
            requests += 1;
            substitutions.push(("/after_status/id", json!(2)));
        }
        if f["action"] == "Inspection"
            && matches!(f["stage"].as_str(), Some("Cancelled" | "DrainCancel"))
        {
            cancels += 1;
            substitutions.push(("/utility/ticket_same", json!(false)));
        }
        if f["lock_released"] == true {
            stops += 1;
            substitutions.push(("/lock_released", json!(false)));
            substitutions.push(("/identity_same", json!(false)));
        }
        for (path, value) in substitutions {
            let mut changed = row.clone();
            let field = changed["data"]
                .pointer_mut(path)
                .context("missing capture field")?;
            ensure!(field != &value);
            *field = value;
            let mut wrong = Vec::with_capacity(events.len() + 256);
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
    ensure!(if paged {
        (3..=256).contains(&pages)
    } else {
        pages == 0
    });
    ensure!(activations == 1);
    ensure!(changes.is_empty() && cancels == 2 && stops == 2 && requests == 8);
    Ok(())
}
