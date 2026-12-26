use super::*;

fn marker(png: &str, present: u64, solid: u64) -> Value {
    json!({"present":present,"png":png,"ready":true,"enabled":true,"solid":solid})
}

fn log(lines: &[Value]) -> String {
    lines
        .iter()
        .map(|v| format!("EXA_MATERIAL_FRAME {v}\n"))
        .collect()
}

#[test]
fn requires_each_enabled_draw_in_readback_order() {
    let mut audit = json!({});
    let mut lines = Vec::new();
    for (i, &name) in WORLD.iter().enumerate() {
        let present = 50 + 7 * i as u64;
        audit["shots"][name] = json!({"present":present,"solid":9});
        lines.push(marker(name, present, 9));
    }
    frames(Mode::World, &audit, &log(&lines)).unwrap();
    for (key, value) in [
        ("present", json!(59)),
        ("png", json!("inventory.png")),
        ("png", json!("../hud.png")),
        ("solid", json!(0)),
        ("solid", json!(10)),
        ("ready", json!(false)),
        ("enabled", json!(false)),
        ("enabled", json!(1)),
        ("extra", json!(true)),
    ] {
        let mut wrong = lines.clone();
        wrong[0][key] = value;
        assert!(frames(Mode::World, &audit, &log(&wrong)).is_err(), "{key}");
    }
    for i in 0..lines.len() {
        let mut wrong = lines.clone();
        wrong.remove(i);
        assert!(frames(Mode::World, &audit, &log(&wrong)).is_err());
        let mut wrong = lines.clone();
        wrong.insert(i, lines[i].clone());
        assert!(frames(Mode::World, &audit, &log(&wrong)).is_err());
    }
    lines.swap(1, 2);
    assert!(frames(Mode::World, &audit, &log(&lines)).is_err());
    lines.swap(1, 2);
    lines[0]["solid"] = json!(0);
    audit["shots"]["hud.png"]["solid"] = json!(0);
    assert!(frames(Mode::World, &audit, &log(&lines)).is_err());
}

#[test]
fn menu_is_never_terrain_and_demo_needs_both_draws() {
    let audit = json!({"before":{"present":11,"solid":8},"after":{"present":29,"solid":7}});
    let text = log(&[marker(DEMO[0], 11, 8), marker(DEMO[1], 29, 7)]);
    frames(Mode::Demo, &audit, &text).unwrap();
    frames(Mode::Menu, &audit, "photo materials installed\n").unwrap();
    assert!(frames(Mode::Menu, &audit, &text).is_err());
    assert!(frames(Mode::Demo, &audit, "photo materials installed\n").is_err());
    for bad in [
        text.replace("before.png", "after.png"),
        text.replace("after.png", "home.png"),
        text.replace("EXA_", "xEXA_"),
        text.replace("\"ready\":", "\"ready\":false,\"ready\":"),
        text.replace("\"enabled\":true,", ""),
        format!("{text}EXA_MATERIAL_FRAME"),
    ] {
        assert!(frames(Mode::Demo, &audit, &bad).is_err());
    }
}

#[test]
fn binds_the_run_to_its_command_build_and_recomputed_outcome() -> Result<()> {
    let dir = Path::new(r"C:\tree\target\r10-native-00000000000000000000000000000001");
    let exe = Path::new(r"C:\tree\target\debug\exa.exe");
    let build = json!({"artifact":{"fresh":false},"sha256":"a"});
    let mut fresh = build.clone();
    fresh["artifact"]["fresh"] = json!(true);
    assert_eq!(
        files::identity(build.clone())?,
        files::identity(fresh.clone())?
    );
    fresh["sha256"] = json!("b");
    assert_ne!(files::identity(build.clone())?, files::identity(fresh)?);
    let report = json!({"host":"wgpu","mode":"native-menu","profile":menu::PROFILE,
        "adapter":ADAPTER,"run":dir,"command":[exe],"build":build,"passed":true,
        "timeout":false,"timeout_seconds":native::LIMIT,"exit":0,"window_exit":0,
        "desktop":"exa-r10-00000000000000000000000000000001","audit":{"exit_present":9},
        "sha256":{"stdout.log":sha256(b""),"result.json":"a","home.png":"b"}});
    launch(Mode::Menu, dir, exe, &build, &report)?;
    assert!(launch(Mode::World, dir, exe, &build, &report).is_err());
    for (key, value) in [
        ("passed", json!(false)),
        ("exit", json!(1)),
        ("error", json!("failed")),
        ("desktop", json!("Default")),
        ("run", json!("other")),
        ("build", json!({})),
        ("command", json!([exe, "--demo"])),
    ] {
        let mut wrong = report.clone();
        wrong[key] = value;
        assert!(
            launch(Mode::Menu, dir, exe, &build, &wrong).is_err(),
            "{key}"
        );
    }
    let raw = serde_json::to_vec_pretty(&report)?;
    check_review(Mode::Menu, &raw, &report, b"")?;
    assert!(check_review(Mode::Menu, &raw, &report, b"changed").is_err());
    for key in [
        "/sha256/result.json",
        "/sha256/home.png",
        "/audit/exit_present",
    ] {
        let mut wrong = report.clone();
        *wrong.pointer_mut(key).unwrap() = Value::Null;
        assert!(check_review(Mode::Menu, &raw, &wrong, b"").is_err());
    }
    Ok(())
}
