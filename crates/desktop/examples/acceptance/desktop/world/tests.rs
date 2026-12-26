use super::*;

fn sample() -> Value {
    json!({"generation":2,"source":1,"layout":{"visible_echoes":0},
        "columns":49,"near":392,"solid":1,"pending":0,
        "authority":{"generation":2,"source":1,"player":1,"life":1,"slot":0,
            "tick":10,"ack":1,"inventory_revision":0,"terrain_revision":8,
            "position":[1,2,3],"predicted":[1,2,3],"echo_turn":null,"echo_count":0}})
}

#[test]
fn checks_authority_and_echo_across_two_connections() -> Result<()> {
    let mut ledger = authority::Ledger::default();
    let mut f = sample();
    ensure!(ledger.observe(&f, "Entering", 1)?);
    ensure!(ledger.observe(&f, "Released(View)", 1)?);
    f["authority"]["slot"] = json!(8);
    ensure!(!ledger.observe(&f, "Slot", 1)?);
    f["authority"]["tick"] = json!(11);
    ensure!(ledger.observe(&f, "Slot", 1)?);
    for (key, value) in [
        ("source", json!(2)),
        ("player", json!(2)),
        ("life", json!(2)),
        ("ack", json!(0)),
        ("slot", json!(6)),
        ("predicted", json!([1, 2, 4])),
        ("position", json!([0, 2, 3])),
        ("inventory_revision", json!(1)),
        ("terrain_revision", json!(9)),
        ("echo_turn", json!(11)),
    ] {
        let mut wrong = f.clone();
        wrong["authority"][key] = value;
        assert!(ledger.observe(&wrong, "Holding", 1).is_err(), "{key}");
    }
    ledger.observe(&f, "Sending", 1)?;
    f["authority"]["echo_turn"] = json!(11);
    f["authority"]["echo_count"] = json!(2);
    assert!(ledger.observe(&f, "Echo", 1).is_err());
    f["authority"]["echo_count"] = json!(1);
    f["layout"]["visible_echoes"] = json!(1);
    ensure!(!ledger.observe(&f, "Echo", 1)?);
    f["authority"]["tick"] = json!(12);
    ensure!(ledger.observe(&f, "Echo", 1)?);
    assert!(ledger.observe(&f, "Entering", 2).is_err());
    let mut next = sample();
    for key in ["source", "generation", "slot", "tick"] {
        next["authority"][key] = json!(match key {
            "source" => 2,
            "generation" => 5,
            "slot" => 8,
            _ => 12,
        });
    }
    next["source"] = json!(2);
    next["generation"] = json!(5);
    ensure!(ledger.observe(&next, "Entering", 2)?);
    Ok(())
}

#[test]
fn rejects_unbounded_duplicate_or_ambiguous_events() {
    for line in [
        r#"{"us":1,"data":{"present":1,"present":2}}"#,
        &" ".repeat(8193),
        "null xyz",
    ] {
        assert!(log(line).next().unwrap().is_err());
    }
    let mut frame = sample();
    frame["near"] = json!(391);
    assert!(!authority::Ledger::default()
        .observe(&frame, "Entering", 1)
        .unwrap());
}

// Read completed captures in this tree. Mutate one field at a time to isolate the reason for rejection.
#[test]
#[ignore = "requires native-world window evidence"]
fn review_captured_world() -> Result<()> {
    let id = std::env::var("EXA_R10_WORLD_ID")?;
    super::super::tag(super::super::Mode::World, std::slice::from_ref(&id))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target")
        .join(format!("r10-native-{id}"));
    files::inventory(&dir)?;
    let original = records::parse(std::str::from_utf8(&read(
        &dir.join("native-world.json"),
        1 << 20,
    )?)?)?;
    let build = records::parse(std::str::from_utf8(&read(
        &dir.with_extension("build.json"),
        1 << 20,
    )?)?)?;
    ensure!(original["passed"] == true && original["build"] == build);
    ensure!(original["command"] == json!([build["artifact"]["executable"]]));
    let mut report = original.clone();
    verify(&dir, &mut report)?;
    ensure!(report == original);
    let out = dir.join("out");
    let events = read(&out.join("events.jsonl"), 64 << 20)?;
    let result = records::parse(std::str::from_utf8(&read(&out.join("result.json"), 8192)?)?)?;
    let text = std::str::from_utf8(&events)?;
    for (stage, key, value) in [
        ("Pressed(View)", "/authority/source", json!(2)),
        ("Pressed(View)", "/capture", json!("Free")),
        ("Released(View)", "/authority/terrain_revision", json!(0)),
        ("Look(Body)", "/layout/panel", json!("Body")),
        ("Holding", "/authority/predicted/0", json!(99999)),
        ("Holding", "/authority/slot", json!(6)),
        ("Composing", "/layout/labels/河", json!([-1, 0])),
        ("chat.png", "/authority/echo_count", json!(2)),
        ("chat.png", "/layout/visible_echoes", json!(2)),
        ("reopen.png", "/source", json!(1)),
        ("reopen.png", "/authority/generation", json!(2)),
        ("reopen.png", "/authority/slot", json!(0)),
        ("reopen.png", "/near", json!(391)),
        ("reopen.png", "/after_panel", json!("Journal")),
        ("reopen.png", "/authority/echo_count", json!(1)),
        ("reopen.png", "/authority/ack", json!(0)),
        ("Released(Exit)", "/after_flow", json!("Home")),
        ("单人游戏", "/after_present", json!(0)),
        ("身体  B", "/pixel/1", json!(1)),
        ("视角", "/pixel/0", json!(0)),
        ("视角", "/handled", json!(true)),
        ("ime-commit-echo", "", Value::Null),
    ] {
        let mut changed = false;
        let rows = log(text).filter_map(|mut row| {
            if let Ok(record) = &mut row {
                let f = &mut record["data"];
                if !changed
                    && ["stage", "png", "target", "virtual"]
                        .iter()
                        .any(|k| f[*k] == stage)
                {
                    changed = true;
                    if key.is_empty() {
                        return None;
                    }
                    let slot = f.pointer_mut(key).unwrap();
                    assert_ne!(*slot, value);
                    *slot = value.clone();
                }
            }
            Some(row)
        });
        let rejected = route::timeline(rows, &result, &report).is_err();
        ensure!(changed && rejected, "mutation accepted for {stage} {key}");
        println!("rejected {stage} {key}");
    }
    let mut wrong = result.clone();
    wrong["connected"] = json!(true);
    let rows = log(text).map(|row| {
        row.map(|mut row| {
            if row["data"] == result {
                row["data"] = wrong.clone();
            }
            row
        })
    });
    ensure!(route::timeline(rows, &wrong, &report).is_err());
    println!("rejected jointly forged exit states");
    for (key, value) in [
        ("profile", json!("exa-native-menu-v1")),
        ("mode", json!("native-window")),
        ("window_pid", json!(0)),
    ] {
        let mut bad = report.clone();
        bad[key] = value;
        ensure!(route::timeline(log(text), &result, &bad).is_err());
        println!("rejected {key}");
    }
    for source in SHOTS {
        let bytes = read(&out.join(source), 8 << 20)?;
        let rgba = audit::pixels(&bytes, SIZE)?;
        for target in SHOTS {
            let shot = &report["audit"]["shots"][target];
            let accepted = images::check(&rgba, target, shot).is_ok();
            println!("{source} -> {target} accepted={accepted}");
            ensure!(accepted == (source == target));
        }
    }
    Ok(())
}
