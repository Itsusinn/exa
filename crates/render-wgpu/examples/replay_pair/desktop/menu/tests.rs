use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

// Minimal valid production log without initializing a window, GPU, input or audio.
fn fixture() -> (Vec<Value>, Value) {
    let report = json!({"pid":42,"window_pid":42,"exit":0,"window_exit":0,
        "desktop":"desk","mode":"native-menu","profile":PROFILE,"timeout":false});
    let mut data = vec![
        json!({"pid":42,"desktop":"desk","input":"virtual"}),
        json!({"adapter":ADAPTER,"backend":"Vulkan","kind":"DiscreteGpu",
            "driver":"AMD","driver_info":"test"}),
        json!({"os_focus":false}),
        json!({"os_size":[1902,1008]}),
    ];
    let mut page = "Home";
    let mut focus = None;
    let mut scale = 0;
    let mut size = LARGE;
    let mut count = 0;
    for (stage, next, label, event, png) in [
        ("Focus", "Home", "", "focus", ""),
        ("Home", "Home", "单人游戏", "", "home.png"),
        ("River", "Home", "单人游戏", "ArrowDown", "river.png"),
        ("Down", "Home", "多人游戏", "ArrowUp", ""),
        ("Up", "Home", "单人游戏", "Enter", ""),
        ("OpenSingle", "SinglePlayer", "", "", ""),
        ("Single", "SinglePlayer", "沙盒世界", "Escape", "single.png"),
        ("BackSingle", "Home", "", "", ""),
        ("MultiplayerButton", "Home", "单人游戏", "left-down", ""),
        ("MultiplayerPress", "Home", "单人游戏", "left-up", ""),
        ("OpenMulti", "Multiplayer", "", "", ""),
        ("Server", "Multiplayer", "服务器地址与端口", "Tab", ""),
        ("Name", "Multiplayer", "玩家名称", "select-all", ""),
        ("Selected", "Multiplayer", "玩家名称", "ime-preedit", ""),
        (
            "Composing",
            "Multiplayer",
            "玩家名称",
            "ime-commit-echo",
            "",
        ),
        (
            "Multi",
            "Multiplayer",
            "玩家名称",
            "Escape",
            "multiplayer.png",
        ),
        ("BackMulti", "Home", "", "", ""),
        ("ToSettings", "Home", "多人游戏", "ArrowDown", ""),
        ("SettingsButton", "Home", "设置", "Enter", ""),
        ("OpenSettings", "Settings", "", "", ""),
        ("Auto", "Settings", "界面缩放", "ArrowRight", ""),
        ("Saving", "Settings", "界面缩放", "", ""),
        ("Settings", "Settings", "界面缩放", "resize", "settings.png"),
        ("Resizing", "Settings", "界面缩放", "Escape", ""),
        ("BackSettings", "Home", "", "", ""),
        ("Small", "Home", "设置", "left-down", "small.png"),
        ("ExitPress", "Home", "设置", "left-up", ""),
        ("Exiting", "None", "", "", ""),
    ] {
        count += 1;
        let after = (!label.is_empty()).then_some(label);
        let new_scale = if stage == "Saving" { 100 } else { scale };
        let action = match stage {
            "Exiting" => "RequestExit",
            "Saving" => "Settings",
            _ => "None",
        };
        data.push(json!({
            "present":count,"stage":stage,"size":size,"dpi":1.25,
            "ppp":if size == LARGE { 1.25 } else { 1.0 },"seconds":count,
            "page":page,"focus":focus,"scale_percent":scale,"action":action,
            "after_page":next,"after_focus":after,"after_scale_percent":new_scale,
            "readback":!png.is_empty(),"png":(!png.is_empty()).then_some(png),
            "focused":count > 1,"home_labels":if page == "Home" {4} else {1},
            "preedit":count == 15,"committed":matches!(count,16|17),
            "percent":matches!(count,23..=25),
            "flow":if count == 28 { "Exited" } else { "Home" },"capture":"Free",
            "connected":false,"local_running":false,"shutdown_pending":false,
            "solid":0,"near":0,"pending":0,"columns":0
        }));
        (page, focus, scale) = (next, after, new_scale);
        if !event.is_empty() {
            let mut row = json!({"virtual":event,"after_present":count});
            if event == "left-down" {
                row["pixel"] = if size == LARGE {
                    json!([160, 440])
                } else {
                    json!([121, 440])
                };
            } else if event == "resize" {
                size = SMALL;
                row["request_size"] = json!(size);
            }
            data.push(row);
            if event == "resize" {
                data.push(json!({"os_size":size}));
            }
        }
    }
    data.push(
        json!({"desktop":"desk","profile":PROFILE,"passed":true,"controller":"Exited",
        "presented":count,"elapsed_ms":data.len()*1000,"readbacks":SHOTS,
        "system_input":false,"scanout_verified":false,"scale_percent":100,
        "connected":false,"local_running":false}),
    );
    let log = data
        .into_iter()
        .enumerate()
        .map(|(i, data)| json!({"us":i*1_000_000,"data":data}))
        .collect();
    (log, report)
}

fn check(log: &[Value], report: &Value) -> Result<Value> {
    route::timeline(log, &log.last().unwrap()["data"], report)
}

#[test]
fn validates_transitions_even_when_summary_claims_success() {
    let (log, report) = fixture();
    let audit = check(&log, &report).unwrap();
    assert_eq!(audit["shots"].as_array().unwrap().len(), 6);
    assert_eq!(audit["virtual"].as_array().unwrap().len(), 19);
    for (stage, key, value) in [
        ("Focus", "capture", json!("Captured")),
        ("Home", "present", json!(0)),
        ("River", "seconds", json!(2.9)),
        ("Down", "focus", json!("多人游戏")),
        ("OpenSingle", "page", json!("SinglePlayer")),
        ("Single", "after_focus", Value::Null),
        ("Server", "action", json!("Start")),
        ("Name", "connected", json!(true)),
        ("Selected", "committed", json!(true)),
        ("Composing", "preedit", json!(false)),
        ("Multi", "committed", json!(false)),
        ("Multi", "local_running", json!(true)),
        ("BackMulti", "flow", json!("Entering")),
        ("Saving", "scale_percent", json!(100)),
        ("Saving", "after_scale_percent", json!(0)),
        ("Settings", "action", json!("Settings")),
        ("Settings", "percent", json!(false)),
        ("Small", "png", json!("after.png")),
        ("Small", "size", json!(LARGE)),
        ("Small", "ppp", json!(1.25)),
        ("Exiting", "action", json!("None")),
    ] {
        let mut bad = log.clone();
        let row = bad
            .iter_mut()
            .find(|r| r["data"]["stage"] == stage)
            .unwrap();
        row["data"][key] = value;
        assert!(check(&bad, &report).is_err(), "{stage} {key}");
    }
    for (event, key, value) in [
        ("focus", "after_present", json!(2)),
        ("left-down", "pixel", json!([50, 80])),
        ("ime-commit-echo", "virtual", json!("ime-preedit")),
        ("resize", "request_size", json!(LARGE)),
        ("left-up", "text", json!("unexpected")),
    ] {
        let mut bad = log.clone();
        let row = bad
            .iter_mut()
            .find(|r| r["data"]["virtual"] == event)
            .unwrap();
        row["data"][key] = value;
        assert!(check(&bad, &report).is_err(), "{event} {key}");
    }
    for i in 0..log.len() {
        if log[i]["data"].get("os_focus").is_some()
            || log[i]["data"]["os_size"] == json!([1902, 1008])
        {
            continue;
        }
        let mut bad = log.clone();
        bad.remove(i);
        assert!(check(&bad, &report).is_err(), "missing line {i}");
        if log[i]["data"].get("os_size").is_some() {
            continue;
        }
        let mut bad = log.clone();
        bad.insert(i, log[i].clone());
        assert!(check(&bad, &report).is_err(), "duplicate line {i}");
    }
}

#[test]
fn rejects_other_modes_and_mismatched_process() {
    let (log, report) = fixture();
    for (key, wrong) in [
        ("window_pid", json!(21)),
        ("exit", json!(1)),
        ("window_exit", json!(1)),
        ("timeout", json!(true)),
        ("mode", json!("native-window")),
        ("profile", json!("exa-desktop-demo-v1")),
    ] {
        let mut bad = report.clone();
        bad[key] = wrong;
        assert!(check(&log, &bad).is_err(), "{key}");
    }
    for (key, wrong) in [
        ("readbacks", json!(["before.png", "after.png"])),
        ("profile", json!("exa-desktop-demo-v1")),
        ("system_input", json!(true)),
        ("controller", json!("Home")),
        ("scale_percent", json!(0)),
        ("elapsed_ms", json!(91_000)),
    ] {
        let mut bad = log.clone();
        bad.last_mut().unwrap()["data"][key] = wrong;
        assert!(check(&bad, &report).is_err(), "{key}");
    }
}

#[test]
fn requires_each_file_and_only_default_settings_with_new_scale() -> Result<()> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("m5e2-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir)?;
    let user = dir.join("user");
    fs::create_dir(&user)?;
    let cfg = user.join("settings.cfg");
    ensure!(settings(&user).is_err());
    fs::write(&cfg, SETTINGS.replace("100", "110"))?;
    ensure!(settings(&user).is_err());
    fs::write(
        &cfg,
        format!("{SETTINGS}\n[interface]\nscale_percent=100\n"),
    )?;
    ensure!(settings(&user).is_err());
    fs::write(&cfg, SETTINGS)?;
    settings(&user)?;
    let cache = user.join(".cache/AMD/VkCache");
    fs::create_dir_all(&cache)?;
    fs::write(cache.join("DEAD1234.parc"), "driver")?;
    settings(&user)?;
    fs::write(user.join("client.uuid"), "unexpected")?;
    ensure!(settings(&user).is_err());
    fs::write(cache.join("world3d.bin"), "unexpected")?;
    ensure!(user_files(&cache, 3).is_err());
    let out = dir.join("out");
    fs::create_dir(&out)?;
    for name in SHOTS {
        let error = inventory(&out, &SHOTS).unwrap_err();
        ensure!(error.to_string().contains(name));
        fs::write(out.join(name), "fixture")?;
    }
    inventory(&out, &SHOTS)?;
    fs::write(out.join("before.png"), "unexpected")?;
    ensure!(inventory(&out, &SHOTS).is_err());
    Ok(())
}

#[test]
fn title_alone_or_changes_outside_river_cannot_pass() {
    let mut a = vec![0; 1280 * 800 * 4];
    let paint = |img: &mut [u8], x: usize, y: usize| {
        for j in y..y + 12 {
            let offset = (1280 * j + x) * 4;
            img[offset..offset + 200 * 4].fill(255);
        }
    };
    paint(&mut a, 130, 200);
    paint(&mut a, 1020, 420);
    assert!(images::controls(&a, LARGE, SHOTS[0]).is_err());
    let mut b = a.clone();
    paint(&mut b, 950, 740);
    assert!(images::motion(&a, &b).is_err());
    paint(&mut b, 450, 680);
    images::motion(&a, &b).unwrap();
    paint(&mut b, 800, 190);
    assert!(images::motion(&a, &b).is_err());
}

#[test]
#[ignore = "read-only review of EXA_R10_MENU_ID from this tree without launching the client"]
fn review_captured_pages() -> Result<()> {
    let id = std::env::var("EXA_R10_MENU_ID")?;
    super::super::tag(super::super::Mode::Menu, std::slice::from_ref(&id))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("r10-native-{id}"));
    local(&dir)?;
    local(&dir.join("native-menu.json"))?;
    let mut report = records::parse(&fs::read_to_string(dir.join("native-menu.json"))?)?;
    let original = report.clone();
    verify(&dir, &mut report)?;
    if original["passed"] == true {
        ensure!(report == original);
    }
    for source in [SHOTS[0], SHOTS[2], SHOTS[3], SHOTS[4]] {
        let rgba = audit::pixels(&fs::read(dir.join("out").join(source))?, LARGE)?;
        for target in [SHOTS[0], SHOTS[2], SHOTS[3], SHOTS[4]] {
            let accepted = images::controls(&rgba, LARGE, target).is_ok();
            println!("{source} -> {target} accepted={accepted}");
            assert_eq!(accepted, source == target);
        }
    }
    Ok(())
}
