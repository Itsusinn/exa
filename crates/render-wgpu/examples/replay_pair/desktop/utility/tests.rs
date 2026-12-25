//! Build negative cases in memory without creating a playable world or replacement capture.
use super::*;
use ledger::{Balance, Book};
use stream::Stream;

const ID: &str = "0123456789ab4cde8abc0123456789ab";

#[test]
fn exact_loss_survives_event_encoding_and_rejects_changed_ticket() -> Result<()> {
    let mut n = 3.25_f64 / 0.01801528;
    let mut energy = 271700.;
    for _ in 0..6 {
        let next = n - 0.5 / 0.01801528;
        energy *= next / n;
        n = next;
    }
    let mut a = initial();
    a["devices"][3]["contents"][0]["moles"] = json!(n);
    a["devices"][3]["internal_energy_j"] = json!(energy);
    a["coal"] = json!(1);
    a["slots"][2][2] = json!(1);
    a["slots"]
        .as_array_mut()
        .unwrap()
        .push(json!([12, "exa:drinking_water", 3]));
    a["water"] = json!(3);
    a["devices"][2]["stock"] = json!(3);
    let parsed = records::parse(&serde_json::to_string(&a)?)?;
    let sample = authority::Sample::read(&parsed)?;
    let mut f = json!({"stage":"Drain","utility":{"inspection":4,
        "confirmation":"排空常压罐 #4 将损失全部原水（约 0.25 L），不会获得饮用水。\n物质的量约 13.877 mol，内能约 20900 J。",
        "exact":format!("精确损耗　{n} mol 原水，内能 {energy} J。")},
        "layout":{"boxes":{"取消":[1,1,5,2],"summary":[1,2,5,3],"确认排空":[1,3,5,4],"exact":[1,4,5,5]}}});
    panel::confirmation(&f, &sample)?;
    f["utility"]["exact"] = json!("精确损耗　13.877 mol 原水，内能 20900 J。");
    assert!(panel::confirmation(&f, &sample).is_err());
    Ok(())
}

#[test]
fn cancellation_rejection_and_expansion_are_not_submissions() {
    for (stage, label) in [
        ("Cancelled", "取消"),
        ("DrainCancel", "取消"),
        ("MaxPage", "PageDown"),
        ("Max", "64 份"),
        ("MaxTop", "PageUp"),
        ("Rejected", "整批领取 64 份饮用水"),
        ("Details", "展开详情"),
        ("Discard", "确认弃置"),
        ("Drain", "确认排空"),
    ] {
        assert!(panel::submission(stage, label).is_none());
    }
    assert_eq!(panel::submission("Drained", "确认排空"), Some((8, 4)));
    assert_eq!(
        panel::submission("Claimed", "整批领取 3 份饮用水"),
        Some((4, 3))
    );
}

#[test]
fn readback_hash_exists_only_on_its_frame_and_covers_alpha() -> Result<()> {
    let mut rgba = vec![0_u8; 1280 * 800 * 4];
    let hash = sha256(&rgba);
    let original = json!({"present":1,"stage":"Enter","size":SIZE,"readback":true,"png":"hud.png",
        "surface_ready":true,"near":392,"columns":49,"pending":0,"solid":1,
        "authority":{"ack":1},"rgba_sha256":hash});
    let check = |f: &Value, shot| -> Result<()> {
        let log = format!("{}\n", json!({"us":1,"data":f}));
        Stream::new(log.as_bytes())?.present("Enter", shot)?;
        Ok(())
    };
    check(&original, Some("hud.png"))?;
    evidence::bind(&rgba, &original)?;
    *rgba.last_mut().unwrap() = 1;
    assert!(evidence::bind(&rgba, &original).is_err());
    assert!(evidence::bind(&rgba[4..], &original).is_err());
    let mut wrong = original.clone();
    wrong.as_object_mut().unwrap().remove("rgba_sha256");
    assert!(check(&wrong, Some("hud.png")).is_err());
    for bad in [
        Value::Null,
        json!("A".repeat(64)),
        json!("a".repeat(63)),
        json!("g".repeat(64)),
    ] {
        wrong["rgba_sha256"] = bad;
        assert!(check(&wrong, Some("hud.png")).is_err());
    }
    wrong["readback"] = json!(false);
    wrong["png"] = Value::Null;
    wrong["rgba_sha256"] = json!(hash);
    assert!(check(&wrong, None).is_err());
    wrong.as_object_mut().unwrap().remove("rgba_sha256");
    check(&wrong, None)?;
    Ok(())
}

pub(super) fn initial() -> Value {
    let mut devices = vec![];
    for (index, kind) in [
        "exa:utility/generator",
        "exa:utility/cable",
        "exa:utility/purifier",
        "exa:tank",
    ]
    .into_iter()
    .enumerate()
    {
        let mut d = json!({"id":index+1,"kind":kind,"revision":index+1,"enabled":false,
            "stock":null,"origin":[29+index,110,30],"reading":null,"contents":[],"internal_energy_j":0});
        if index == 0 || index == 2 {
            d["stock"] = json!(0);
        }
        if index == 3 {
            d["contents"] = json!([{"material":"icheme:water","moles":3.25/0.01801528}]);
            d["internal_energy_j"] = json!(271700.);
        }
        devices.push(d);
    }
    json!({"player":1,"source":1,"generation":2,"life":1,"inventory":1,"position":[31.5,110.,33.5],
        "status":null,"slot":8,"tick":100,"ack":8,"coal":2,"water":0,"devices":devices,
        "slots":[[0,"exa:wood",2],[8,"exa:utility/cable",1],[11,"exa:coal_ore",2]]})
}

#[test]
fn rejects_wrong_device_stale_session_and_reused_receipt_clock() -> Result<()> {
    use authority::Sample;
    let a = initial();
    let first = Sample::read(&a)?;
    for (key, value) in [
        ("/devices/0/id", json!(3)),
        ("/devices/2/kind", json!("exa:tank")),
        ("/devices/3/contents/0/material", json!("air")),
        ("/slots/2/0", json!(10)),
        ("/water", json!(3)),
        ("/coal", json!(1)),
        ("/devices/1/enabled", json!(true)),
    ] {
        let mut bad = a.clone();
        *bad.pointer_mut(key).unwrap() = value;
        assert!(Sample::read(&bad).is_err());
    }
    let mut next = a.clone();
    next["player"] = json!(9);
    next["generation"] = json!(5);
    assert!(Sample::read(&next)?.follows(&first, true).is_err());
    next["source"] = json!(2);
    let second = Sample::read(&next)?;
    second.follows(&first, true)?;
    assert!(second.follows(&first, false).is_err());
    next["devices"][1]["revision"] = json!(5);
    assert!(Sample::read(&next)?.follows(&first, true).is_err());
    let mut book = Book::default();
    book.dispatch(1, &json!({"id":1,"request_id":1,"success":null}))?;
    let mut loaded = a;
    loaded["status"] = json!({"id":1,"request_id":1,"success":true});
    let mut f = json!({"present":20,"authority":loaded});
    book.sample(&f, &Sample::read(&f["authority"])?, false)?;
    assert!(book.waiting(106, 1)?);
    f["present"] = json!(21);
    let after = &mut f["authority"];
    after["coal"] = json!(1);
    after["slots"][2][2] = json!(1);
    after["inventory"] = json!(2);
    after["devices"][0]["stock"] = json!(960000000);
    after["devices"][0]["revision"] = json!(5);
    after["tick"] = json!(107);
    let settled = Sample::read(after)?;
    settled.follows(&first, false)?;
    book.sample(&f, &settled, false)?;
    book.ready(107, 1)?;
    assert!(!book.waiting(107, 1)?);
    Ok(())
}

#[test]
fn refuses_wrong_root_or_mode_before_opening_files() -> Result<()> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    let dir = target.join(format!("r10-native-{ID}"));
    fixture::source(ID, &dir)?;
    assert!(fixture::source(ID, &dir.join("user")).is_err());
    assert!(fixture::source(ID, &target.join("r10-native-other")).is_err());
    let mut report = json!({"pid":42,"window_pid":42,"exit":0,"window_exit":0,"timeout_seconds":240,
        "timeout":false,"host":"wgpu","mode":"native-utility","profile":PROFILE,"adapter":ADAPTER,
        "desktop":format!("exa-r10-{ID}")});
    let pid = json!({"us":0,"data":{"pid":42,"input":"virtual","desktop":report["desktop"]}});
    let gpu = json!({"us":1,"data":{"kind":"DiscreteGpu","backend":"Vulkan","adapter":ADAPTER,"driver":"d","driver_info":"v"}});
    let events = format!("{pid}\n{gpu}\n");
    Stream::new(events.as_bytes())?.startup(&report)?;
    report["mode"] = json!("native-industry");
    assert!(Stream::new(events.as_bytes())?.startup(&report).is_err());
    Ok(())
}

#[test]
fn rejects_other_directories_versions_variants_and_identities() -> Result<()> {
    let token = archive::uuid(ID)?;
    assert_eq!(token, "01234567-89ab-4cde-8abc-0123456789ab");
    for bad in [
        ID.to_uppercase(),
        ID.replace("4cde", "7cde"),
        ID.replace("8abc", "cabc"),
        token.clone(),
        format!("../{ID}"),
        format!("{ID}\n"),
    ] {
        assert!(archive::uuid(&bad).is_err());
    }
    let player = u128::from_str_radix(ID, 16)?.to_be_bytes();
    archive::player(&player, token.as_bytes())?;
    assert!(archive::player(&player.repeat(2), token.as_bytes()).is_err());
    assert!(archive::player(&player, token.replace('0', "1").as_bytes()).is_err());
    assert!(archive::canonical(format!("{token}\n").as_bytes()).is_err());
    Ok(())
}

#[test]
fn refuses_mixed_archive_and_wrong_mode() -> Result<()> {
    let mut data = b"DNG3D001\xdc\x00\x10\x1d\x93\x00\xcc\x80\x00\xcd\x30\x39\x90\x90".to_vec();
    let mut reference = b"\xd9\x24".to_vec();
    reference.extend(archive::uuid(ID)?.as_bytes());
    data.extend(&reference);
    data.push(0xc0);
    data.extend(reference.repeat(2));
    use archive::Phase::{Initial, Saved};
    for (phase, other, start_x, start_z, width) in [
        (Initial, Saved, 0_i8, 0_i8, 4_i8),
        (Saved, Initial, -2, -1, 7),
    ] {
        let mut data = data.clone();
        data.extend([0xdc, 0, (width * width) as u8]);
        for x in start_x..start_x + width {
            for z in start_z..start_z + width {
                data.extend([0x92, x as u8, z as u8]);
            }
        }
        let end = data.len();
        data.extend(&reference);
        data.extend(b"\xa8survival\x92");
        data.extend(&reference);
        data.extend(b"\x93\x00\x00\x02");
        let m = archive::manifest(&data, phase)?;
        assert_eq!(m.regions.len(), phase.keys().len());
        assert!(m.regions.contains(&format!("r-0-0-{}.rkyv", m.generation)));
        assert!(archive::manifest(&data, other).is_err());
        for i in 0..data.len() {
            assert!(archive::manifest(&data[..i], phase).is_err());
        }
        for i in [11, 61, 99, 137, 139, 142, end, end + 39, data.len() - 5] {
            let mut wrong = data.clone();
            wrong[i] ^= 1;
            assert!(archive::manifest(&wrong, phase).is_err(), "offset {i}");
        }
        // Reject an unseen column in the same region even if the count matches.
        let mut shifted = data.clone();
        shifted[141] = (start_x + width) as u8;
        assert!(archive::manifest(&shifted, phase).is_err());
        let mut duplicate = data.clone();
        duplicate.copy_within(140..143, 143);
        assert!(archive::manifest(&duplicate, phase).is_err());
    }
    Ok(())
}

#[test]
fn rejects_all_misnamed_readbacks() -> Result<()> {
    let mut log = String::new();
    for (index, name) in SHOTS.iter().enumerate() {
        let mut row = json!({"us":index,"data":{"present":index+1,"stage":"Shot","size":SIZE,
            "readback":true,"png":name,"rgba_sha256":sha256(name.as_bytes()),"surface_ready":true,"near":392,"columns":49,
            "pending":0,"solid":1,"authority":{"ack":1}}});
        for other in SHOTS {
            row["data"]["png"] = json!(other);
            let bytes = format!("{log}{row}\n");
            let mut stream = Stream::new(bytes.as_bytes())?;
            for prev in &SHOTS[..index] {
                stream.present("Shot", Some(prev))?;
            }
            assert_eq!(stream.present("Shot", Some(name)).is_ok(), other == *name);
        }
        row["data"]["png"] = json!(name);
        log.push_str(&format!("{row}\n"));
    }
    Ok(())
}

#[test]
fn rejects_phantom_receipts_wrong_balance_and_false_reopen() -> Result<()> {
    let mut book = Book::default();
    book.observe(&Value::Null)?;
    let mut state = Balance {
        fuel: 0,
        coal: 2,
        reserve: 0,
        water: 0,
        moles: 3.25 / 0.01801528,
        energy: 271700.,
        generator: false,
        purifier: false,
    };
    book.balance(&state, 0)?;
    for (index, id) in [1, 3, 1, 3, 3, 1, 1, 4].into_iter().enumerate() {
        let n = index + 1;
        let pending = json!({"id":id,"request_id":n,"success":null});
        let ok = json!({"id":id,"request_id":n,"success":true});
        assert!(book.observe(&pending).is_err());
        assert!(book.observe(&ok).is_err());
        assert!(book.dispatch(2, &pending).is_err());
        book.dispatch(id, &pending)?;
        assert!(book.dispatch(id, &pending).is_err());
        assert!(book
            .observe(&json!({"id":id,"request_id":n+1,"success":true}))
            .is_err());
        assert!(!book.observe(&pending)?);
        assert!(book.observe(&ok)?);
        assert!(!book.observe(&ok)?);
        assert!(book.observe(&pending).is_err());
        book.settled(n)?;
        match n {
            1 => {
                state.fuel = 960_000_000;
                state.coal = 1;
            }
            2 => state.purifier = true,
            3 => {
                state.generator = true;
                state.reserve = 6;
                state.fuel = 958_200_000;
                state.moles = 0.25 / 0.01801528;
                state.energy = 20900.;
            }
            4 => {
                state.water = 3;
                state.reserve = 3;
            }
            5 => state.purifier = false,
            6 => state.generator = false,
            7 => state.fuel = 0,
            8 => {
                state.energy = 0.;
                state.moles = 0.;
            }
            _ => unreachable!(),
        }
        state.fuel += 1;
        assert!(book.balance(&state, n).is_err());
        state.fuel -= 1;
        state.energy += 1.;
        assert!(book.balance(&state, n).is_err());
        state.energy -= 1.;
        book.balance(&state, n)?;
    }
    let facts = json!({"water":3,"reserve":3});
    let reopened = json!({"generation":5,"source":2,"status":null,"ack":1});
    assert!(book.reopened(&facts, &reopened).is_err());
    let stop = json!({"stage":"Stop","flow":"Home","manifest_bytes":2048,"identity_same":true,
        "lock_released":true,"connected":false,"local_running":false,"local_error":false,
        "shutdown_pending":false});
    for key in [
        "lock_released",
        "identity_same",
        "connected",
        "local_running",
        "shutdown_pending",
    ] {
        let mut wrong = stop.clone();
        wrong[key] = json!(!stop[key].as_bool().unwrap());
        assert!(book.stop(&wrong, &facts).is_err());
    }
    book.stop(&stop, &facts)?;
    assert!(book
        .reopened(&json!({"water":3,"reserve":0}), &reopened)
        .is_err());
    assert!(book
        .reopened(&facts, &json!({"generation":5,"source":2,"status":{"id":4,"request_id":8,"success":true},"ack":1}))
        .is_err());
    book.reopened(&facts, &reopened)?;
    Ok(())
}
