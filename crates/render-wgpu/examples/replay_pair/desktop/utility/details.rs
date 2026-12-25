//! Exercise both stable rows through the verifier. Reservation and readback occupy separate frames.
use super::*;

const TICKET: &str = "排空常压罐 #4 将损失全部原水（约 0.25 L），不会获得饮用水。\n物质的量约 13.877 mol，内能约 20900 J。";

fn expanded() -> Value {
    let mut f = paging::shortage();
    let moles = 0.25 / 0.01801528;
    f["stage"] = json!("Details");
    f["readback"] = json!(false);
    f["png"] = Value::Null;
    f["utility"] = json!({"target":4,"inspection":4,"selected":null,"amount":null,
        "confirmation":TICKET,"ticket_same":true,"details":true,
        "exact":format!("精确损耗　{moles} mol 原水，内能 20900 J。"),
        "drawing":{"devices":4,"solid_parts":1,"preview_parts":0,"calls":[1]}});
    f["layout"]["boxes"] = json!({"设备检查":[10,10,90,30],"summary":[10,40,200,60],
        "exact":[10,70,300,90],"取消":[10,100,50,120],"确认排空":[60,100,150,120],
        "收起详情":[10,130,100,150],"moles":[10,160,200,180]});
    let a = &mut f["authority"];
    a["status"] = json!({"id":1,"request_id":7,"success":true});
    a["water"] = json!(3);
    a["slots"]
        .as_array_mut()
        .unwrap()
        .push(json!([12, "exa:drinking_water", 3]));
    a["devices"][0]["stock"] = json!(0);
    a["devices"][2]["enabled"] = json!(false);
    a["devices"][2]["stock"] = json!(3);
    a["devices"][2]["reading"] = Value::Null;
    a["devices"][3]["contents"][0]["moles"] = json!(moles);
    a["devices"][3]["internal_energy_j"] = json!(20900.);
    f
}

fn sequence(count: usize) -> Vec<Value> {
    let mut f = expanded();
    let key = |name| {
        json!({"virtual":"key","key":name,"edges":["down","up"],
        "panel":"Inspection","scope":"Scope(1)","capture":"Free","ui_consumed":true})
    };
    let mut rows = Vec::new();
    if count > 0 {
        rows.push(f.clone());
        rows.push(key("PageDown"));
    }
    f["layout"]["boxes"]["energy"] = json!([10, 190, 200, 210]);
    if count == 0 {
        rows.push(f.clone());
    } else {
        rows.extend(std::iter::repeat_n(f.clone(), count));
    }
    f["readback"] = json!(true);
    f["png"] = json!("details.png");
    f["rgba_sha256"] = json!("a".repeat(64));
    rows.push(f);
    if count > 0 {
        rows.push(key("PageUp"));
        let mut top = expanded();
        top["stage"] = json!("Confirm");
        rows.push(top);
    }
    rows
}

fn review(rows: &[Value], times: &[u64]) -> Result<()> {
    let mut events = Vec::new();
    let mut frames = 0;
    let mut batches = 0;
    // Consume the first nine readbacks to preserve the tenth image's index and timing.
    for name in &SHOTS[..9] {
        frames += 1;
        let f = json!({"present":frames,"stage":"prior","readback":true,"size":SIZE,
            "png":name,"rgba_sha256":"a".repeat(64),"surface_ready":true,
            "near":392,"columns":49,"pending":0,"solid":1,"authority":{"ack":1}});
        serde_json::to_writer(&mut events, &json!({"us":frames,"data":f}))?;
        events.push(b'\n');
    }
    let mut us = 10;
    let mut times = times.iter();
    for mut row in rows[1..].iter().cloned() {
        us += 1;
        if row.get("virtual").is_some() {
            batches += 1;
            row["batch"] = json!(batches);
            row["after_present"] = json!(frames);
        } else {
            frames += 1;
            row["present"] = json!(frames);
            if row["stage"] == "Details" && row["readback"] == false {
                us = 100_000 + *times.next().context("missing test timestamp")?;
            }
        }
        serde_json::to_writer(&mut events, &json!({"us":us,"data":row}))?;
        events.push(b'\n');
    }
    let mut r = Review::new(&events)?;
    for name in &SHOTS[..9] {
        r.log.present("prior", Some(name))?;
    }
    r.f = records::parse(&serde_json::to_string(&rows[0])?)?;
    r.last = Some(Sample::read(&r.f["authority"])?);
    r.state.panel = "Inspection";
    r.state.flow = "World";
    r.state.scope = 1;
    r.device = 4;
    r.ticket = Some(TICKET.into());
    for (i, id) in ledger::TARGETS[..7].iter().enumerate() {
        r.book
            .dispatch(*id, &json!({"id":id,"request_id":i+1,"success":null}))?;
        r.book
            .observe(&json!({"id":id,"request_id":i+1,"success":true}))?;
    }
    r.read_details()?;
    ensure!(r.log.frames == frames && r.log.batches == batches);
    r.book.settled(7)
}

#[test]
fn reserve_no_later_than_256_then_read_next_frame() -> Result<()> {
    review(&sequence(0), &[])?;
    for count in [3, 256, 257] {
        let mut times = vec![0; count];
        times[count - 1] = 900_000;
        assert_eq!(review(&sequence(count), &times).is_ok(), count <= 256);
    }
    assert!(review(&sequence(3), &[0, 1, 899_999]).is_err());
    assert!(review(&sequence(4), &[0, 1, 900_000, 900_001]).is_err());
    Ok(())
}

#[test]
fn both_detail_lines_must_match_the_armed_frame() -> Result<()> {
    for label in ["moles", "energy"] {
        let mut moving = sequence(4);
        moving[2]["layout"]["boxes"][label][0] = json!(11);
        review(&moving, &[0, 900_000, 900_001, 900_002])?;
        for i in 2..=5 {
            let mut wrong = sequence(3);
            wrong[i]["layout"]["boxes"][label][0] = json!(11);
            assert!(review(&wrong, &[0, 1, 900_000]).is_err());
            wrong[i]["layout"]["boxes"]
                .as_object_mut()
                .unwrap()
                .remove(label)
                .unwrap();
            assert!(review(&wrong, &[0, 1, 900_000]).is_err());
        }
    }
    Ok(())
}

#[test]
fn reject_ticket_changes_input_and_wrong_return() {
    let times = [0, 1, 900_000];
    for (i, path, value) in [
        (2, "/utility/ticket_same", json!(false)),
        (3, "/authority/status/request_id", json!(8)),
        (3, "/authority/devices/3/internal_energy_j", json!(0)),
        (4, "/utility/target", json!(3)),
        (4, "/focused", json!(false)),
        (5, "/utility/confirmation", json!("其他票据")),
        (6, "/key", json!("PageDown")),
        (7, "/utility/exact", json!("其他内能")),
    ] {
        let mut wrong = sequence(3);
        *wrong[i].pointer_mut(path).unwrap() = value;
        assert!(review(&wrong, &times).is_err(), "{path}");
    }
    let mut extra = sequence(3);
    extra.insert(3, extra[1].clone());
    assert!(review(&extra, &times).is_err());
    let mut unnecessary = sequence(3);
    unnecessary[0] = sequence(0)[0].clone();
    assert!(review(&unnecessary, &times).is_err());
}
