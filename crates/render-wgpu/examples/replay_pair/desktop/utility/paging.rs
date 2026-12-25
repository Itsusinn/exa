//! Pass synthetic events through the real verifier. Both branches must press, release and stabilize.
use super::*;

pub(super) fn shortage() -> Value {
    let mut a = tests::initial();
    a["coal"] = json!(1);
    a["slots"][2][2] = json!(1);
    a["devices"][0]["stock"] = json!(960_000_000);
    a["devices"][2]["enabled"] = json!(true);
    a["devices"][2]["reading"] = json!({"thermal":null,"temperature_k":null,"pressure_pa":null,
        "volume_m3":0,"capacity_m3":0,"flow_m3_s":0,"status":"供电不足"});
    a["status"] = json!({"id":3,"request_id":2,"success":true});
    json!({"stage":"Shortage","present":0,"size":SIZE,"dpi":1.25,"ppp":1.25,
        "flow":"World","generation":2,"source":1,"scope":"Scope(1)","ready":true,
        "connected":true,"local_running":true,"shutdown_pending":false,"local_error":false,
        "layout":{"panel":"Inspection","consumes":true,"editing":false,"boxes":{
            "设备检查":[10,10,60,30],"shortage":[10,50,60,70],"饮用水　可取 0 份":[10,80,180,100],
            "上次本人请求 #2":[10,140,200,160],"整批领取 1 份饮用水":[100,200,300,220]}},
        "page":"None","focus":null,"capture":"Free","focused":true,"action":"None",
        "readback":true,"png":"shortage.png","near":392,"columns":49,"pending":0,
        "solid":1,"surface_ready":true,"authority":a,
        "utility":{"amount":1,"inspection":3,"target":3,"selected":null,"confirmation":null,
            "ticket_same":false,"exact":null,"details":false,"drawing":{}},
        "after_panel":"Inspection","after_focus":null,"after_flow":"World","after_scope":"Scope(1)",
        "after_capture":"Free","after_generation":2,"after_source":1,"after_local_running":true,
        "after_editing":false,"after_shutdown_pending":false,"after_consumes":true})
}

fn sequence(scroll: bool) -> Vec<Value> {
    let mut top = shortage();
    let mut rows = Vec::new();
    let mut shown = top.clone();
    shown["layout"]["boxes"]["64 份"] = json!([100, 600, 160, 620]);
    if scroll {
        rows.push(top.clone());
        shown["layout"]["boxes"] = json!({"设备检查":[10,10,60,30],
            "整批领取 1 份饮用水":[100,100,300,120],"64 份":[100,596,160,616]});
    } else {
        rows.push(shown.clone());
    }
    let key = |name| json!({"virtual":"key","edges":["down","up"],"ui_consumed":true,"key":name});
    if scroll {
        rows.push(key("PageDown"));
        shown["stage"] = json!("MaxPage");
        rows.push(shown.clone());
        shown["layout"]["boxes"]["64 份"] = json!([100, 600, 160, 620]);
        rows.extend([shown.clone(), shown.clone(), shown.clone()]);
    }
    top["utility"]["amount"] = json!(64);
    let boxes = top["layout"]["boxes"].as_object_mut().unwrap();
    boxes.remove("整批领取 1 份饮用水");
    boxes.insert("整批领取 64 份饮用水".into(), json!([100, 200, 300, 220]));
    for (stage, target, pixel) in [
        ("Max", "64 份", [130, 610]),
        ("Rejected", "整批领取 64 份饮用水", [200, 210]),
    ] {
        if stage == "Rejected" {
            shown = top.clone();
            if scroll {
                rows.push(key("PageUp"));
                shown["stage"] = json!("MaxTop");
                rows.push(shown.clone());
            }
        }
        shown["stage"] = json!(stage);
        rows.push(json!({"virtual":"hover","target":target,"pixel":pixel}));
        rows.push(shown.clone());
        rows.push(json!({"virtual":"left-down","target":target,"pixel":pixel,
            "ui_consumed":true,"handled":true}));
        rows.push(shown.clone());
        rows.push(json!({"virtual":"left-up","target":target}));
        shown["action"] = json!("Inspection");
        rows.push(shown.clone());
        if stage == "Max" && !scroll {
            shown = top.clone();
            shown["stage"] = json!(stage);
        } else if stage == "Rejected" {
            shown["layout"]["boxes"]["rejected"] = json!([10, 250, 200, 280]);
        }
        shown["action"] = json!("None");
        rows.push(shown.clone());
    }
    for frame in &mut rows[1..] {
        if frame.get("present").is_some() {
            frame["readback"] = json!(false);
            frame["png"] = Value::Null;
        }
    }
    rows
}

pub(super) fn review(rows: &[Value]) -> Result<()> {
    review_at(rows, &[0, 300_000, 600_000, 900_000, 900_001])
}

fn review_at(rows: &[Value], times: &[u64]) -> Result<()> {
    let mut times = times.iter();
    let mut us = 0;
    let mut frames = 0;
    let mut batches = 0;
    let mut events = Vec::new();
    for mut row in rows[1..].iter().cloned() {
        if row.get("virtual").is_some() {
            batches += 1;
            row["batch"] = json!(batches);
            row["after_present"] = json!(frames);
            row["panel"] = json!("Inspection");
            row["capture"] = json!("Free");
            row["scope"] = json!("Scope(1)");
        } else {
            frames += 1;
            row["present"] = json!(frames);
        }
        us = if row["stage"] == "MaxPage" {
            100_000 + *times.next().context("missing test timestamp")?
        } else {
            us + 1
        };
        serde_json::to_writer(&mut events, &json!({"us":us,"data":row}))?;
        events.push(b'\n');
    }
    let mut r = Review::new(&events)?;
    r.f = records::parse(&serde_json::to_string(&rows[0])?)?;
    r.last = Some(Sample::read(&r.f["authority"])?);
    r.device = 3;
    r.state.panel = "Inspection";
    r.state.flow = "World";
    r.state.scope = 1;
    let adjusting = r.f["stage"] == "Produced";
    let settled = if adjusting { 3 } else { 2 };
    for (n, id) in [(1, 1), (2, 3), (3, 1)].into_iter().take(settled) {
        r.book
            .dispatch(id, &json!({"id":id,"request_id":n,"success":null}))?;
        r.book
            .observe(&json!({"id":id,"request_id":n,"success":true}))?;
    }
    if adjusting {
        r.select_three()?;
    } else {
        r.reject_batch()?;
    }
    ensure!(r.log.frames == frames && r.log.batches == batches);
    r.book.settled(settled)
}

#[test]
fn only_scroll_for_missing_preset_then_restore_once() -> Result<()> {
    let direct = sequence(false);
    let rows = sequence(true);
    review(&direct)?;
    review(&rows)?;
    for (i, value) in [
        (0, direct[0].clone()),
        (1, rows[13].clone()),
        (13, rows[1].clone()),
    ] {
        let mut wrong = rows.clone();
        wrong[i] = value;
        assert!(review(&wrong).is_err());
    }
    for i in [1, 5, 12, 13, 14] {
        let mut wrong = rows.clone();
        wrong.remove(i);
        assert!(review(&wrong).is_err());
        let mut wrong = rows.clone();
        wrong.insert(i, rows[i].clone());
        assert!(review(&wrong).is_err());
    }
    let mut missing = direct;
    missing[0] = rows[0].clone();
    assert!(review(&missing).is_err());
    Ok(())
}

#[test]
fn claim_amount_tracks_each_visible_button() -> Result<()> {
    let rows = sequence(true);
    let hide = |f: &mut Value| {
        f["layout"]["boxes"]
            .as_object_mut()
            .unwrap()
            .remove("整批领取 1 份饮用水")
            .unwrap();
        f["utility"]["amount"] = Value::Null;
    };
    let mut hidden = rows.clone();
    for i in [2, 3] {
        hide(&mut hidden[i]);
        review(&hidden)?;
        let mut wrong = hidden.clone();
        wrong[i]["utility"]["amount"] = json!(1);
        assert!(review(&wrong).is_err());
        let mut wrong = hidden.clone();
        wrong[i]["utility"]
            .as_object_mut()
            .unwrap()
            .remove("amount")
            .unwrap();
        assert!(review(&wrong).is_err());
        let mut wrong = hidden.clone();
        wrong[i]["layout"]["boxes"]["整批领取 2 份饮用水"] = json!([100, 100, 300, 120]);
        wrong[i]["utility"]["amount"] = json!(2);
        assert!(review(&wrong).is_err());
        wrong[i]["utility"]["amount"] = json!(1);
        assert!(review(&wrong).is_err());
        let mut wrong = rows.clone();
        wrong[i]["utility"]["amount"] = Value::Null;
        assert!(review(&wrong).is_err());
        let mut wrong = rows.clone();
        wrong[i]["layout"]["boxes"]["整批领取 2 份饮用水"] = json!([100, 100, 300, 120]);
        assert!(review(&wrong).is_err());
    }
    hidden[2] = rows[2].clone();
    review(&hidden)?;
    let mut missing_top = hidden.clone();
    missing_top[14]["layout"]["boxes"]
        .as_object_mut()
        .unwrap()
        .remove("整批领取 64 份饮用水")
        .unwrap();
    missing_top[14]["utility"]["amount"] = Value::Null;
    assert!(review(&missing_top).is_err());
    hide(&mut hidden[0]);
    assert!(review(&hidden).is_err());
    Ok(())
}

#[test]
fn first_stable_box_at_elapsed_threshold_is_mandatory() -> Result<()> {
    let rows = sequence(true);
    // The first frame follows the key by 99_999 us. Exclude both this delay and the extra microsecond before hover.
    assert!(review_at(&rows, &[0, 300_000, 600_000, 899_999]).is_err());
    review_at(&rows, &[0, 300_000, 600_000, 900_000])?;
    review_at(&rows, &[0, 900_001, 900_002, 900_003])?;
    assert!(review_at(&rows, &[0, 600_000, 599_999, 900_000]).is_err());
    let mut three = rows.clone();
    three.remove(2);
    review_at(&three, &[0, 899_999, 900_000])?;
    let mut late = rows.clone();
    late.insert(6, rows[5].clone());
    assert!(review_at(&late, &[0, 1, 2, 900_000, 900_001]).is_err());
    review_at(&late, &[0, 1, 2, 899_999, 900_000])?;
    // A width change resets the three-frame count even when the centre stays fixed.
    let mut changed = rows.clone();
    changed[3]["layout"]["boxes"]["64 份"] = json!([99, 600, 161, 620]);
    assert!(review(&changed).is_err());
    changed.insert(6, rows[5].clone());
    review(&changed)?;
    Ok(())
}

#[test]
fn first_page_counts_toward_the_256_frame_limit() -> Result<()> {
    for count in [256, 257] {
        let mut rows = sequence(true);
        rows.splice(5..5, std::iter::repeat_n(rows[5].clone(), count - 4));
        let mut times = vec![0; count];
        times[count - 1] = 900_000;
        assert_eq!(review_at(&rows, &times).is_ok(), count == 256);
    }
    Ok(())
}

#[test]
fn hover_uses_first_settled_frame_and_stays_put_until_release() -> Result<()> {
    let rows = sequence(true);
    let first = &rows[2]["layout"]["boxes"]["64 份"];
    assert_ne!(first, &rows[3]["layout"]["boxes"]["64 份"]);
    review(&rows)?;
    let mut early = rows.clone();
    early.swap(5, 6);
    assert!(review(&early).is_err());
    for i in [6, 8] {
        let mut wrong = rows.clone();
        wrong[i]["pixel"] = json!([130, 606]);
        assert!(review(&wrong).is_err());
        wrong[i]["pixel"] = json!([130, 610.0001]);
        assert!(review(&wrong).is_err());
    }
    for i in [7, 9] {
        let mut drift = rows.clone();
        drift[i]["layout"]["boxes"]["64 份"] = first.clone();
        assert!(review(&drift).is_err());
    }
    Ok(())
}

#[test]
fn no_early_claim_or_change_during_paging() {
    let rows = sequence(true);
    for (i, path, value) in [
        (2, "/stage", json!("MaxTop")),
        (2, "/utility/inspection", json!(1)),
        (2, "/utility/target", json!(4)),
        (2, "/authority/devices/2/stock", json!(1)),
        (2, "/authority/devices/2/reading/status", json!("运行")),
        (2, "/utility/amount", json!(64)),
        (2, "/action", json!("Inspection")),
        (3, "/utility/amount", json!(64)),
        (3, "/focused", json!(false)),
        (6, "/target", json!("整批领取 64 份饮用水")),
        (11, "/authority/status/request_id", json!(3)),
        (12, "/authority/devices/0/stock", json!(959_700_000)),
        (14, "/utility/amount", json!(1)),
        (15, "/pixel", json!([130, 610])),
    ] {
        let mut wrong = rows.clone();
        *wrong[i].pointer_mut(path).unwrap() = value;
        assert!(review(&wrong).is_err(), "{path}");
    }
    for (i, label) in [
        (2, "64 份"),
        (3, "64 份"),
        (14, "上次本人请求 #2"),
        (14, "shortage"),
        (14, "饮用水　可取 0 份"),
        (14, "整批领取 64 份饮用水"),
    ] {
        let mut wrong = rows.clone();
        wrong[i]["layout"]["boxes"]
            .as_object_mut()
            .unwrap()
            .remove(label)
            .unwrap();
        assert!(review(&wrong).is_err(), "{label}");
    }
    let mut early = rows.clone();
    early[2]["readback"] = json!(true);
    early[2]["png"] = json!("shortage.png");
    early[2]["rgba_sha256"] = json!("a".repeat(64));
    assert!(review(&early).is_err());
    let mut early = rows.clone();
    early[11]["after_status"] = json!({"id":3,"request_id":3,"success":null});
    assert!(review(&early).is_err());
    let mut early = rows;
    early[9]["layout"]["boxes"]["rejected"] = json!([10, 250, 200, 280]);
    assert!(review(&early).is_err());
}
