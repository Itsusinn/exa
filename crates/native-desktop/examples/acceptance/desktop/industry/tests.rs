use super::{stream::Stream, *};

#[test]
fn rejects_extra_text_or_second_command() -> Result<()> {
    let mut command = input::Command::default();
    let slash = json!({"virtual":"key","key":"Slash"});
    let text = json!({"virtual":"text","text":"industry kit"});
    let enter = json!({"virtual":"key","key":"Enter"});
    assert!(command.advance(&text).is_err());
    command.advance(&slash)?;
    assert!(command
        .advance(&json!({"virtual":"text","text":"/industry kit"}))
        .is_err());
    command.advance(&text)?;
    assert!(command.advance(&text).is_err());
    command.advance(&enter)?;
    assert!(command.advance(&slash).is_err());
    assert!(command.advance(&enter).is_err());
    Ok(())
}

#[test]
fn rejects_wrong_pixel_unpaired_release_and_forged_motion() -> Result<()> {
    let mut pointer = input::Pointer::default();
    let layout = json!({"panel":"Home","consumes":true,"boxes":{"单人游戏":[10,20,50,40]}});
    assert!(
        pointer.down(&layout, "单人游戏").is_err(),
        "Accepted invalid single-player button press"
    );
    let mut expected = pointer.hover(&layout, "单人游戏")?;
    input::pixel(&mut expected, &json!({"pixel":[30,30]}))?;
    assert!(input::pixel(&mut expected, &json!({"pixel":[31,30]})).is_err());
    pointer.down(&layout, "单人游戏")?;
    pointer.up("单人游戏")?;
    assert!(
        pointer.up("单人游戏").is_err(),
        "Accepted invalid single-player button release"
    );
    let point = [0., 0., -2.];
    let row = json!({"point":point,"dx":0,"dy":0,"eye":[0,0,0],"yaw":0,"pitch":0});
    input::motion(&mut None, point, &row)?;
    for (key, bad) in [
        ("eye", json!([1, 0, 0])),
        ("yaw", json!(0.5)),
        ("pitch", json!(0.2)),
        ("dx", json!(1)),
        ("dy", json!(1)),
        ("point", json!([0, 0, -3])),
    ] {
        let mut forged = row.clone();
        forged[key] = bad;
        assert!(input::motion(&mut None, point, &forged).is_err(), "{key}");
    }
    Ok(())
}

#[test]
fn rejects_false_meter_and_replaced_preview() -> Result<()> {
    let mut drawing = json!({"devices":1,"solid_parts":3,"calls":[1,0],"labels":5,
        "glyphs":47,"meter":[1,2,3],"rows":[[1,"Tag","TK  常压罐  #1"],
        [1,"Quantity","液量  0.0%"],[1,"Volume","0.000 / 23.399 m³"],
        [1,"Pressure","绝压  101.33 kPa"],[1,"Range","显示 0–200 kPa"]]});
    pixels::meter_rows(&drawing, 1)?;
    assert!(pixels::meter_rows(&drawing, 2).is_err());
    for (line, column, value) in [
        (1, 2, "液量  0.000 / 23.399 m³"),
        (2, 2, "0.000 / 24.000 m³"),
        (1, 1, "Volume"),
        (2, 1, "Quantity"),
        (3, 2, "绝压  105.00 kPa"),
    ] {
        let mut bad = drawing.clone();
        bad["rows"][line][column] = json!(value);
        assert!(pixels::meter_rows(&bad, 1).is_err());
    }
    drawing["rows"].as_array_mut().unwrap().remove(2);
    assert!(pixels::meter_rows(&drawing, 1).is_err());
    let mut bytes = [180u8, 50, 40, 255].repeat(1280 * 800);
    assert!(pixels::preview(&bytes, true).is_err());
    for (i, row) in bytes.as_chunks_mut::<5120>().0.iter_mut().enumerate() {
        for pixel in row.as_chunks_mut::<4>().0 {
            pixel[0] += (i % 50) as u8;
        }
    }
    pixels::preview(&bytes, true)?;
    assert!(pixels::preview(&bytes, false).is_err());
    assert!(pixels::meter(&bytes, &json!([300, 300, 500, 600])).is_err());
    Ok(())
}

#[test]
fn rejects_unchanged_draft_fake_import_and_wrong_application() -> Result<()> {
    let saved = &document(6)["design"];
    let changed = &document(7)["design"];
    assert_eq!(designs(saved, changed, saved, saved)?, 6);
    assert!(designs(saved, saved, saved, saved).is_err());
    assert!(designs(saved, changed, changed, changed).is_err());
    assert!(designs(saved, changed, saved, changed).is_err());
    let mut altered = saved.clone();
    altered["spec"]["pressure_pa"] = json!(410000);
    assert!(designs(&altered, changed, &altered, &altered).is_err());
    Ok(())
}

#[test]
fn rejects_duplicate_debit_stale_control_and_fake_reopen() -> Result<()> {
    let before = json!({"tank_count":1,"pump_count":1,
        "tank":{"id":1,"revision":1,"diameter":3,"height":4,"running":false},
        "pump":{"id":2,"revision":2,"diameter":0,"height":0,"running":false}});
    let mut after = before.clone();
    after["pump"]["running"] = json!(true);
    after["pump"]["revision"] = json!(3);
    ledger::controlled(&before, &after)?;
    ledger::restored(&after, &after)?;
    for (path, value) in [
        ("/pump/id", json!(3)),
        ("/pump/revision", json!(2)),
        ("/pump/running", json!(false)),
        ("/tank_count", json!(0)),
        ("/pump_count", json!(u64::MAX)),
        ("/tank/height", json!(3)),
    ] {
        let mut bad = after.clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(ledger::controlled(&before, &bad).is_err(), "{path}");
        assert!(ledger::restored(&after, &bad).is_err(), "{path}");
    }
    Ok(())
}

fn rows(events: &[Value]) -> Vec<u8> {
    let mut out = Vec::new();
    for (us, data) in events.iter().enumerate() {
        serde_json::to_writer(&mut out, &json!({"us":us,"data":data})).unwrap();
        out.push(b'\n');
    }
    out
}

#[test]
fn rejects_missing_reordered_or_substituted_events() -> Result<()> {
    let frame = json!({"present":1,"stage":"hud","readback":true,"png":"hud.png",
        "size":SIZE,"near":392,"columns":49,"pending":0,"solid":1,"authority":{"ack":1}});
    let input = json!({"batch":1,"after_present":1,"virtual":"focus"});
    let check = |data: &[u8]| -> Result<()> {
        let mut stream = Stream::new(data)?;
        stream.present("hud", true)?;
        stream.input(json!({"virtual":"focus"}))
    };
    let original = rows(&[frame.clone(), input.clone()]);
    check(&original)?;
    assert!(check(&original[..original.len() - 1]).is_err());
    assert!(check(&rows(std::slice::from_ref(&frame))).is_err());
    assert!(check(&rows(&[input.clone(), frame.clone()])).is_err());
    for (i, key, value) in [
        (0, "png", json!("reopen.png")),
        (0, "readback", json!(false)),
        (0, "present", json!(2)),
        (1, "batch", json!(2)),
        (1, "after_present", json!(0)),
    ] {
        let mut events = [frame.clone(), input.clone()];
        events[i][key] = value;
        assert!(check(&rows(&events)).is_err(), "{key}");
    }
    Ok(())
}

#[test]
fn rejects_wrong_mode_or_window_owner() -> Result<()> {
    let desktop = "exa-r10-0123456789abcdef0123456789abcdef";
    let mut report = json!({"pid":3,"window_pid":3,"exit":0,"window_exit":0,
        "timeout_seconds":240,"timeout":false,"host":"wgpu","mode":"native-industry",
        "profile":PROFILE,"adapter":ADAPTER,"desktop":desktop});
    let data = rows(&[
        json!({"pid":3,"input":"virtual","desktop":desktop}),
        json!({"adapter":ADAPTER,"kind":"DiscreteGpu","backend":"Vulkan",
            "driver":"test","driver_info":"test"}),
    ]);
    Stream::new(&data)?.startup(&report)?;
    report["mode"] = json!("native-world");
    assert!(Stream::new(&data)?.startup(&report).is_err());
    report["mode"] = json!("native-industry");
    report["window_pid"] = json!(4);
    assert!(Stream::new(&data)?.startup(&report).is_err());
    Ok(())
}

#[test]
fn checks_meter_offset_and_wrapped_view() -> Result<()> {
    let frame = json!({"authority":{"position":[35.5,25.002,28.5],"tank":{"origin":[33,25,30]}},
        "industry":{"drawing":{"meter":[34.984028,26.739,30.206068]}}});
    let point = route::build::beside(&frame)?;
    assert_eq!(point, [35.40519, 26.739, 30.33344]);
    let mut shifted = frame.clone();
    shifted["industry"]["drawing"]["meter"][1] = json!(26.7);
    assert!(route::build::beside(&shifted).is_err());
    let wrong = json!({"point":[0,1,-1],"eye":[0,1,0],"yaw":0,"pitch":0,"dx":0,"dy":0});
    assert!(input::motion(&mut None, point, &wrong).is_err());
    let yaw = -std::f64::consts::FRAC_PI_2;
    let first = json!({"point":[-1,0,0],"eye":[0,0,0],"yaw":0,"pitch":0,"dx":yaw/0.0025,"dy":0});
    let mut last = None;
    input::motion(&mut last, [-1., 0., 0.], &first)?;
    let wrapped = yaw.rem_euclid(std::f64::consts::TAU);
    let next = json!({"point":[0,10,-0.01],"eye":[0,0,0],"yaw":wrapped,"pitch":0,
        "dx":-wrapped/0.0025,"dy":-10_f64.atan2(0.01)/0.0025});
    input::motion(&mut last, [0., 10., -0.01], &next)?;
    assert_eq!(last.unwrap()[1], 1.45);
    Ok(())
}

#[test]
fn rejects_wrong_source_and_unearned_inventory() -> Result<()> {
    let mut f = json!({"stage":"Slash","flow":"World",
        "authority":{"generation":2,"source":1,"player":1,"tick":50,"ack":2,
            "position":[4,5,6],"slot":0,"inventory":0,"kit":null,"slots":[null,null,null],
            "tank_count":0,"pump_count":0,"column_count":0,"tank":null,"pump":null,"readings":null},
        "industry":{"file":null,"drawing":{"devices":0}}});
    let mut book = ledger::Book::default();
    book.observe(&f, 1)?;
    f["authority"]["source"] = json!(2);
    assert!(book.observe(&f, 1).is_err());
    f["authority"]["source"] = json!(1);
    f["authority"]["inventory"] = json!(1);
    assert!(book.observe(&f, 1).is_err());
    Ok(())
}

#[test]
fn rejects_forged_exit_even_when_both_records_agree() -> Result<()> {
    let result = json!({"desktop":"desk","profile":PROFILE,"passed":true,
        "controller":"Exited","presented":12,"elapsed_ms":0,"readbacks":SHOTS,
        "system_input":false,"scanout_verified":false,"batches":3,"stops":2,
        "manifest_bytes":300,"identity_same":true,"design":document(6)["design"],
        "connected":false,"local_running":false,"shutdown_pending":false,"local_error":false});
    let check = |r: &Value| -> Result<()> {
        let data = rows(std::slice::from_ref(r));
        let mut s = Stream::new(&data)?;
        s.completed_fixture();
        s.finish(
            r,
            &json!("desk"),
            &[json!({}), json!({"manifest_bytes":300})],
        )?;
        Ok(())
    };
    check(&result)?;
    for (key, value) in [
        ("design", document(7)["design"].clone()),
        ("connected", json!(true)),
        ("identity_same", json!(false)),
        ("manifest_bytes", json!(301)),
        ("stops", json!(1)),
    ] {
        let mut bad = result.clone();
        bad[key] = value;
        assert!(check(&bad).is_err(), "{key}");
    }
    Ok(())
}

#[test]
fn rejects_early_delayed_or_repeated_capture() -> Result<()> {
    let mut waiting = json!({"present":1,"stage":"CapturePump","readback":false,"png":null,
        "size":SIZE,"capture":"Free","after_capture":"Free","after_panel":"None",
        "after_consumes":false,"layout":{"panel":"None","consumes":true,
        "boxes":{"free":[1,1,20,20]}}});
    let mut ready = waiting.clone();
    ready["present"] = json!(2);
    ready["layout"]["consumes"] = json!(false);
    let hover = json!({"virtual":"hover","target":"视角","pixel":[640,400],
        "batch":1,"after_present":2});
    let check = |data: Vec<u8>| -> Result<()> {
        let mut stream = Stream::new(&data)?;
        let mut blocked = true;
        loop {
            let f = stream.present("CapturePump", false)?;
            if input::available(&f, blocked)? {
                return stream.input(input::Pointer::default().hover(&f["layout"], "视角")?);
            }
            blocked = f["after_consumes"].as_bool().context("input owner")?;
        }
    };
    check(rows(&[waiting.clone(), ready.clone(), hover.clone()]))?;
    assert!(check(rows(&[waiting.clone(), hover.clone()])).is_err());
    let mut late = ready.clone();
    late["present"] = json!(3);
    assert!(check(rows(&[waiting.clone(), ready.clone(), late, hover.clone()])).is_err());
    assert!(input::available(&waiting, false).is_err());
    waiting["capture"] = json!("Captured");
    assert!(input::available(&waiting, true).is_err());
    ready["after_consumes"] = json!(true);
    assert!(input::available(&ready, false).is_err());
    Ok(())
}

#[test]
fn rejects_single_line_and_replaced_tower_buttons() -> Result<()> {
    let boxes = json!({"建造规格":[422,107,615,138],"tower":[422,160,574,200],
        "导入塔体设计":[430,272,526,292],"应用并预览":[430,344,510,364]});
    let base = [20u8, 28, 29, 255];
    let gold = [226, 183, 114, 255];
    let gray = [50, 50, 50, 255];
    let paint = |bytes: &mut [u8], [l, t, r, b]: [usize; 4], color: [u8; 4]| {
        for y in t..b {
            for x in l..r {
                let offset = (y * 1280 + x) * 4;
                bytes[offset..offset + 4].copy_from_slice(&color);
            }
        }
    };
    let mut bytes = base.repeat(1280 * 800);
    for y in [164, 184] {
        for x in (425..570).step_by(9) {
            paint(&mut bytes, [x, y, x + 3, y + 12], gold);
        }
    }
    paint(&mut bytes, [422, 264, 858, 300], gray);
    paint(&mut bytes, [422, 336, 858, 372], gold);
    pixels::tower(&bytes, &boxes, 1.)?;
    for area in [
        [422, 160, 574, 180],
        [422, 180, 574, 200],
        [550, 264, 605, 300],
        [675, 336, 730, 372],
    ] {
        let mut wrong = bytes.clone();
        paint(&mut wrong, area, base);
        assert!(pixels::tower(&wrong, &boxes, 1.).is_err(), "{area:?}");
    }
    paint(&mut bytes, [422, 160, 574, 200], base);
    for x in (425..570).step_by(9) {
        paint(&mut bytes, [x, 171, x + 3, 189], gold);
    }
    assert!(pixels::tower(&bytes, &boxes, 1.).is_err());
    Ok(())
}

// An optional failed placement capture is a read-only negative sample. Never emit a passing summary.
#[test]
fn rejects_obscured_meter_and_stale_projection() -> Result<()> {
    pixels::projection(&json!([720, 170, 820, 320]))?;
    for bounds in [
        [660, 170, 820, 320],
        [720, 159, 820, 320],
        [720, 170, 1281, 320],
        [720, 170, 820, 381],
        [720, 170, 779, 320],
        [720, 170, 820, 193],
    ] {
        assert!(pixels::projection(&json!(bounds)).is_err());
    }
    let Some(id) = std::env::var_os("EXA_R10_REJECTED_INDUSTRY_ID") else {
        return Ok(());
    };
    use super::super::{tag, Mode};
    let id = id
        .into_string()
        .map_err(|_| anyhow::anyhow!("identifier encoding"))?;
    tag(Mode::Industry, std::slice::from_ref(&id))?;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let dir = repo.join("target").join(format!("r10-native-{id}"));
    super::super::world::industry_files(&dir)?;
    let out = dir.join("out");
    let load = |p: &Path| records::parse(std::str::from_utf8(&read(p, 1 << 20)?)?);
    let report = load(&dir.join("native-industry.json"))?;
    ensure!(report["passed"] == false && report["profile"] == PROFILE);
    let events = read(&out.join("events.jsonl"), 64 << 20)?;
    let result = load(&out.join("result.json"))?;
    ensure!(route::timeline(&events, &result, &report).is_err());
    let mut shots = json!({});
    for line in std::str::from_utf8(&events)?.lines() {
        ensure!(line.len() <= 8192);
        let row = records::parse(line)?;
        let f = &row["data"];
        if f["readback"] == true {
            let name = f["png"].as_str().context("screenshot name")?;
            ensure!(SHOTS.contains(&name) && shots.get(name).is_none());
            shots[name] = json!({"boxes":f["layout"]["boxes"],"drawing":f["industry"]["drawing"],
                "slot":f["authority"]["slot"],"ppp":f["ppp"]});
        }
    }
    for name in SHOTS {
        let bytes = audit::pixels(&read(&out.join(name), 8 << 20)?, SIZE)?;
        if name == "meter.png" {
            let bounds = &shots[name]["drawing"]["bounds"];
            rect(bounds)?;
            ensure!(pixels::meter(&bytes, bounds).is_err());
            ensure!(pixels::check(&bytes, name, &shots[name]).is_err());
            continue;
        }
        pixels::check(&bytes, name, &shots[name]).context(name)?;
        for target in SHOTS {
            if name != target && target != "meter.png" {
                ensure!(
                    pixels::check(&bytes, target, &shots[target]).is_err(),
                    "{name} -> {target}"
                );
            }
        }
    }
    println!(
        "rejected the old timeline, obscured meter and 110 substitutions; 11 valid images passed"
    );
    Ok(())
}

// Diagnose the old import focus failure only with an explicit sample. Preserve its verdict.
#[test]
fn diagnose_import_focus() -> Result<()> {
    use super::super::{tag, Mode};
    let Some(id) = std::env::var_os("EXA_R10_IMPORT_FAILURE_ID") else {
        return Ok(());
    };
    let id = id
        .into_string()
        .map_err(|_| anyhow::anyhow!("identifier encoding"))?;
    tag(Mode::Industry, std::slice::from_ref(&id))?;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let dir = repo.join("target").join(format!("r10-native-{id}"));
    super::super::world::industry_files(&dir)?;
    let path = dir.join("native-industry.json");
    let raw = read(&path, 1 << 20)?;
    let mut report = records::parse(std::str::from_utf8(&raw)?)?;
    ensure!(report["passed"] == false);
    let error = report["error"]
        .as_str()
        .context("missing first error")?
        .to_owned();
    ensure!(error.starts_with("Imported") && error.contains("after_editing"));
    verify(&dir, &mut report)?;
    ensure!(report["passed"] == false && report["error"] == error);
    println!("diagnose import focus only and preserve the failed capture");
    counterexamples(&dir, &report)?;
    ensure!(read(&path, 1 << 20)? == raw);
    Ok(())
}

// Read authorized captures without changing the originals. Mutate one field in memory at a time.
#[test]
#[ignore = "requires native-industry window evidence"]
fn review_captured_industry() -> Result<()> {
    use super::super::{path, tag, Mode};
    let id = std::env::var("EXA_R10_INDUSTRY_ID")?;
    tag(Mode::Industry, std::slice::from_ref(&id))?;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let dir = repo.join("target").join(format!("r10-native-{id}"));
    super::super::world::industry_files(&dir)?;
    let load = |p: &Path, max| records::parse(std::str::from_utf8(&read(p, max)?)?);
    let raw = read(&dir.join("native-industry.json"), 1 << 20)?;
    let original = records::parse(std::str::from_utf8(&raw)?)?;
    let build = load(&dir.with_extension("build.json"), 1 << 20)?;
    let exe = repo.join("target").join("debug").join("exa.exe");
    ensure!(original["passed"] == true && original["build"] == build);
    ensure!(original["run"] == path(&dir)? && original["command"] == json!([path(&exe)?]));
    ensure!(build["artifact"]["executable"] == path(&exe)?);
    let mut report = original.clone();
    verify(&dir, &mut report)?;
    ensure!(
        serde_json::to_vec_pretty(&report)? == raw,
        "original and recomputed summaries differ"
    );
    counterexamples(&dir, &report)
}

fn counterexamples(dir: &Path, report: &Value) -> Result<()> {
    let out = dir.join("out");
    let events = read(&out.join("events.jsonl"), 64 << 20)?;
    let result = records::parse(std::str::from_utf8(&read(&out.join("result.json"), 8192)?)?)?;
    let mut imported = 0;
    for (index, line) in events.split_inclusive(|&c| c == b'\n').enumerate() {
        if !std::str::from_utf8(line)?.contains("Imported") {
            continue;
        }
        let row = records::parse(std::str::from_utf8(line)?)?;
        if row["data"]["stage"] != "Imported" {
            continue;
        }
        let mut changes = vec![];
        if imported < 3 {
            for key in ["/layout/editing", "/after_editing"] {
                let bit = row["data"]
                    .pointer(key)
                    .and_then(Value::as_bool)
                    .context("editing flag")?;
                changes.push((key, json!(!bit)));
            }
        } else if row["data"]["layout"]["boxes"].get("imported").is_some() {
            changes.push(("/industry/design/spec/trays", json!(7)));
            changes.push(("/after_editing", json!(true)));
        } else if imported == 3 {
            changes.push(("/layout/editing", json!(true)));
        }
        for (key, value) in changes {
            let mut altered = row.clone();
            *altered["data"]
                .pointer_mut(key)
                .context("negative import case")? = value;
            let mut wrong = Vec::new();
            for (n, entry) in events.split_inclusive(|&c| c == b'\n').enumerate() {
                if n == index {
                    serde_json::to_writer(&mut wrong, &altered)?;
                    wrong.push(b'\n');
                } else {
                    wrong.extend_from_slice(entry);
                }
            }
            ensure!(
                route::timeline(&wrong, &result, report).is_err(),
                "import {imported} {key}"
            );
        }
        imported += 1;
    }
    ensure!(imported >= 4);
    for (stage, key, replacement) in [
        ("hud", "/authority/source", json!(2)),
        ("视角", "/pixel/0", json!(0)),
        ("motion", "/yaw", json!(-1)),
        ("right", "", Value::Null),
        ("blocked", "/industry/preview/blocked", json!(false)),
        ("valid", "/authority/tank_count", json!(1)),
        ("MeterSlot", "/authority/column_count", json!(0)),
        ("Meter", "/industry/drawing/preview_parts", json!(1)),
        ("meter", "/industry/drawing/bounds/3", json!(381)),
        ("meter", "/layout/boxes/inspect/1", json!(400)),
        (
            "meter",
            "/industry/drawing/rows/2/2",
            json!("0.000 / 24.000 m³"),
        ),
        ("inspect", "/industry/inspection", json!(0)),
        ("control", "/authority/pump/revision", json!(0)),
        ("report", "/industry/report/stages", json!(6)),
        ("Changed", "/industry/file/spec/trays", json!(7)),
        ("Changed", "/after_editing", json!(true)),
        ("导入设计", "/target", json!("保存设计")),
        ("导入设计", "/pixel/0", json!(0)),
        ("Imported", "/stage", json!("Frozen")),
        ("Imported", "/industry/design/spec/trays", json!(6)),
        ("Imported", "/industry/report/outdated", json!(false)),
        ("Frozen", "/industry/design/spec/trays", json!(7)),
        ("applied", "/industry/column/spec/trays", json!(7)),
        ("pause", "/industry/menu_layer", json!(false)),
        ("settings", "/industry/drawing/glyphs", json!(0)),
        ("reopen", "/authority/pump/running", json!(false)),
        ("reopen", "/generation", json!(2)),
    ] {
        let mut wrong = Vec::new();
        let mut changed = false;
        for line in std::str::from_utf8(&events)?.split_terminator('\n') {
            if !changed && line.contains(stage) {
                let mut row = records::parse(line)?;
                let data = &mut row["data"];
                if ["stage", "target", "virtual"]
                    .iter()
                    .any(|k| data[*k] == stage)
                {
                    changed = true;
                    if key.is_empty() {
                        continue;
                    }
                    let field = data.pointer_mut(key).context("missing mutation target")?;
                    ensure!(*field != replacement);
                    *field = replacement.clone();
                    serde_json::to_writer(&mut wrong, &row)?;
                    wrong.push(b'\n');
                    continue;
                }
            }
            wrong.extend_from_slice(line.as_bytes());
            wrong.push(b'\n');
        }
        ensure!(
            changed && route::timeline(&wrong, &result, report).is_err(),
            "{stage} {key}"
        );
    }
    let mut rejected = 0;
    for name in SHOTS {
        let png = read(&out.join(name), 8 << 20)?;
        let rgba = audit::pixels(&png, SIZE)?;
        for target in SHOTS {
            let ok = pixels::check(&rgba, target, &report["audit"]["shots"][target]).is_ok();
            println!("{name} -> {target} accepted={ok}");
            ensure!(
                ok == (name == target),
                "image substitution {name} -> {target}"
            );
            rejected += usize::from(!ok);
        }
    }
    ensure!(rejected == 132);
    println!("all 12 originals passed, rejected {rejected} substitutions");
    Ok(())
}

#[test]
fn requires_all_twelve_readbacks_in_order() -> Result<()> {
    let frames = SHOTS.map(|name| {
        json!({"present":SHOTS.iter().position(|n| *n == name).unwrap()+1,
        "stage":name.strip_suffix(".png").unwrap(),"readback":true,"png":name,
        "size":SIZE,"near":392,"columns":49,"pending":0,"solid":1,"authority":{"ack":1}})
    });
    let check = |events: &[Value]| -> Result<()> {
        let data = rows(events);
        let mut stream = Stream::new(&data)?;
        for name in SHOTS {
            stream.present(name.strip_suffix(".png").unwrap(), true)?;
        }
        Ok(())
    };
    check(&frames)?;
    assert!(check(&frames[..11]).is_err());
    for i in 1..SHOTS.len() {
        let mut bad = frames.clone();
        bad[i]["png"] = json!(SHOTS[i - 1]);
        assert!(check(&bad).is_err());
    }
    Ok(())
}

#[test]
fn rejects_missing_meter_rows_tint_and_crossing_edge() -> Result<()> {
    let bounds = json!([300, 200, 400, 300]);
    let mut bytes = [26u8, 35, 39, 255].repeat(1280 * 800);
    let fill = |image: &mut [u8], x: usize, y: usize, color: [u8; 4]| {
        let p = ((y + 200) * 1280 + x + 300) * 4;
        image[p..p + 4].copy_from_slice(&color);
    };
    let starts = [4, 21, 37, 74, 92];
    for top in starts {
        let rgb = if top == 4 || top == 92 {
            [210, 168, 87, 255]
        } else {
            [230, 229, 225, 255]
        };
        for y in top..top + 5 {
            for x in (8..95).step_by(5) {
                fill(&mut bytes, x, y, rgb);
            }
        }
    }
    pixels::meter(&bytes, &bounds)?;
    for top in starts {
        let mut wrong = bytes.clone();
        for y in top..top + 5 {
            for x in 0..100 {
                fill(&mut wrong, x, y, [26, 35, 39, 255]);
            }
        }
        assert!(pixels::meter(&wrong, &bounds).is_err(), "{top}");
    }
    for (width, color) in [(1, [255, 239, 211, 255]), (10, [122, 58, 64, 255])] {
        let mut wrong = bytes.clone();
        for y in 0..100 {
            for x in 38..38 + width {
                fill(&mut wrong, x, y, color);
            }
        }
        assert!(pixels::meter(&wrong, &bounds).is_err());
    }
    Ok(())
}

#[test]
fn rejects_changed_background_readings_and_partial_layout() -> Result<()> {
    let meter = json!({"devices":1,"solid_parts":74,"calls":[1,0],"labels":5,
        "glyphs":47,"meter":[34.984028,26.739,30.206068],"bounds":[727,366,828,492],
        "rows":[[1,"Tag","TK  常压罐  #1"],[1,"Quantity","液量  0.0%"],
        [1,"Volume","0.000 / 23.399 m³"],[1,"Pressure","绝压  101.33 kPa"],
        [1,"Range","显示 0–200 kPa"]]});
    let mut background = meter.clone();
    background["devices"] = json!(2);
    background["rows"].as_array_mut().unwrap().extend([
        json!([2, "Tag", "P  输送泵  #2"]),
        json!([2, "Control", "已启用"]),
        json!([2, "Flow", "无流量"]),
    ]);
    pixels::background(&background, &meter, 1, 2)?;
    for (path, value) in [
        ("/rows/0/0", json!(2)),
        ("/rows/1/2", json!("液量  1.0%")),
        ("/rows/2/2", json!("0.000 / 24.000 m³")),
        ("/rows/3/2", json!("绝压  100.00 kPa")),
        ("/rows/4/2", json!("显示 0–400 kPa")),
        ("/labels", json!(4)),
        ("/glyphs", json!(46)),
        ("/meter/2", json!(30.3)),
    ] {
        let mut wrong = background.clone();
        *wrong.pointer_mut(path).unwrap() = value;
        assert!(pixels::background(&wrong, &meter, 1, 2).is_err(), "{path}");
    }
    background["rows"].as_array_mut().unwrap().remove(3);
    assert!(pixels::background(&background, &meter, 1, 2).is_err());
    Ok(())
}
