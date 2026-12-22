use super::*;

#[test]
fn native_mode_never_accepts_paths_or_replay_options() {
    let id = "deadc0de".repeat(4);
    assert!(tag(Mode::Utility, std::slice::from_ref(&id)).is_err());
    let valid = "0123456789ab4cde8abc0123456789ab".to_owned();
    assert_eq!(
        tag(Mode::Utility, std::slice::from_ref(&valid)).unwrap(),
        valid
    );
    assert!(tag(Mode::Utility, &[valid.to_uppercase()]).is_err());
    let run = format!("{:032x}", 42);
    assert_eq!(tag(Mode::Station, std::slice::from_ref(&run)).unwrap(), run);
    assert_eq!(
        tag(Mode::Operation, std::slice::from_ref(&run)).unwrap(),
        run
    );
    assert!(tag(Mode::Operation, std::slice::from_ref(&valid)).is_err());
    assert!(tag(Mode::Station, &[valid]).is_err());
    assert!(tag(Mode::Utility, &[run]).is_err());
    for mode in [Mode::Demo, Mode::Menu, Mode::World, Mode::Industry] {
        assert_eq!(tag(mode, std::slice::from_ref(&id)).unwrap(), id);
        assert!(tag(mode, &[]).is_err());
    }
    assert!(tag(Mode::Menu, &[id.to_uppercase()]).is_err());
    assert!(tag(Mode::World, &[id.to_uppercase()]).is_err());
    assert!(tag(Mode::Industry, &[id.to_uppercase()]).is_err());
    assert!(tag(Mode::World, &[id.clone(), "--native-menu".into()]).is_err());
    assert!(tag(Mode::Demo, &[id.to_uppercase()]).is_ok());
    for invalid in [
        String::new(),
        "a".repeat(31),
        "a".repeat(33),
        "g".repeat(32),
        format!("..\\{}", &id[3..]),
        format!("C:/{}", &id[3..]),
        format!("{}:", &id[1..]),
        "--sample".into(),
    ] {
        for mode in [
            Mode::Demo,
            Mode::Menu,
            Mode::World,
            Mode::Industry,
            Mode::Utility,
            Mode::Station,
            Mode::Operation,
        ] {
            assert!(tag(mode, std::slice::from_ref(&invalid)).is_err());
            assert!(tag(mode, &[id.clone(), invalid.clone()]).is_err());
        }
    }
    assert!(super::super::options(&["--native-window".into()]).is_err());
    assert!(records::quality_mode("native-window").is_err());
    let profile = json!({"profile":"exa-desktop-demo-v1"});
    for quality in [true, false] {
        assert!(records::profile(&profile, quality).is_err());
    }
}

#[test]
fn rejects_ordinary_build_wrong_host_or_replaced_image() {
    let repo = Path::new(r"C:\work tree");
    let exe = repo.join(r"target\debug\exa.exe");
    let bytes = b"MZ-focus-left-motion-W";
    let build = json!({
        "artifact":{
            "reason":"compiler-artifact", "target":{"name":"exa","kind":["bin"]},
            "features":["default","desktop","window-check"], "profile":{"test":false},
            "manifest_path":repo.join(r"native-desktop\Cargo.toml"), "executable":exe
        },
        "sha256":sha256(bytes)
    });
    check_build(Mode::Demo, &build, repo, &exe, bytes).unwrap();
    assert!(check_build(Mode::Menu, &build, repo, &exe, bytes).is_err());
    let menu = b"MZ-focus-left-motion-W-exa-native-menu-v1";
    let mut both = build.clone();
    both["sha256"] = json!(sha256(menu));
    check_build(Mode::Menu, &both, repo, &exe, menu).unwrap();
    assert!(check_build(Mode::World, &both, repo, &exe, menu).is_err());
    let world = b"MZ-focus-left-motion-W-exa-native-world-v1";
    both["sha256"] = json!(sha256(world));
    check_build(Mode::World, &both, repo, &exe, world).unwrap();
    assert!(check_build(Mode::Menu, &both, repo, &exe, world).is_err());
    assert!(check_build(Mode::Industry, &both, repo, &exe, world).is_err());
    let industry = b"MZ-focus-left-motion-W-exa-native-industry-v1";
    both["sha256"] = json!(sha256(industry));
    check_build(Mode::Industry, &both, repo, &exe, industry).unwrap();
    assert!(check_build(Mode::Utility, &both, repo, &exe, industry).is_err());
    let utility = b"MZ-focus-left-motion-W-exa-native-utility-v1";
    let mut only = both.clone();
    only["sha256"] = json!(sha256(utility));
    check_build(Mode::Utility, &only, repo, &exe, utility).unwrap();
    assert!(check_build(Mode::Industry, &only, repo, &exe, utility).is_err());
    assert!(check_build(Mode::Station, &only, repo, &exe, utility).is_err());
    let station = b"MZ-focus-left-motion-W-exa-native-station-v1";
    let mut station_build = only.clone();
    station_build["sha256"] = json!(sha256(station));
    check_build(Mode::Station, &station_build, repo, &exe, station).unwrap();
    assert!(check_build(Mode::Operation, &station_build, repo, &exe, station).is_err());
    assert!(check_build(Mode::Utility, &station_build, repo, &exe, station).is_err());
    assert!(check_build(Mode::World, &both, repo, &exe, industry).is_err());
    assert!(check_build(Mode::Industry, &both, repo, &exe, b"MZ-ordinary").is_err());
    assert!(check_build(Mode::Demo, &build, repo, &exe, b"MZ-replaced").is_err());
    let mut ordinary = build.clone();
    ordinary["sha256"] = json!(sha256(b"MZ-ordinary"));
    assert!(check_build(Mode::Demo, &ordinary, repo, &exe, b"MZ-ordinary").is_err());
    for (key, value) in [
        ("/artifact/features", json!(["default", "desktop"])),
        ("/artifact/executable", json!(r"C:\other\exa.exe")),
        ("/artifact/manifest_path", json!(r"C:\other\Cargo.toml")),
        ("/artifact/target/name", json!("exa-render-wgpu")),
        ("/artifact/profile/test", json!(true)),
        ("/sha256", Value::Null),
    ] {
        let mut bad = build.clone();
        *bad.pointer_mut(key).unwrap() = value;
        assert!(
            check_build(Mode::Demo, &bad, repo, &exe, bytes).is_err(),
            "{key}"
        );
    }
}

#[test]
fn isolated_environment_has_no_inherited_paths_or_game_settings() {
    let dir = Path::new(r"C:\new run");
    let raw = String::from_utf16(&environment(Mode::Demo, dir, "desk").unwrap()).unwrap();
    let menu = String::from_utf16(&environment(Mode::Menu, dir, "desk").unwrap()).unwrap();
    assert_ne!(menu, raw);
    assert_eq!(menu.replace("EXA_R10_NATIVE_MENU=1\0", ""), raw);
    let world = String::from_utf16(&environment(Mode::World, dir, "desk").unwrap()).unwrap();
    assert_ne!(world, raw);
    assert_eq!(world.replace("EXA_R10_NATIVE_WORLD=1\0", ""), raw);
    let quality = String::from_utf16(&environment(Mode::Quality, dir, "desk").unwrap()).unwrap();
    assert_ne!(quality, raw);
    assert_eq!(quality.replace("EXA_R10_NATIVE_QUALITY=1\0", ""), raw);
    let horizon = String::from_utf16(&environment(Mode::Horizon, dir, "desk").unwrap()).unwrap();
    assert_ne!(horizon, raw);
    assert_eq!(horizon.replace("EXA_R10_NATIVE_HORIZON=1\0", ""), raw);
    let industry = String::from_utf16(&environment(Mode::Industry, dir, "desk").unwrap()).unwrap();
    assert_ne!(industry, raw);
    assert_eq!(industry.replace("EXA_R10_NATIVE_INDUSTRY=1\0", ""), raw);
    let utility = String::from_utf16(&environment(Mode::Utility, dir, "desk").unwrap()).unwrap();
    assert_ne!(utility, raw);
    assert_eq!(utility.replace("EXA_R10_NATIVE_UTILITY=1\0", ""), raw);
    let station = String::from_utf16(&environment(Mode::Station, dir, "desk").unwrap()).unwrap();
    assert_ne!(station, raw);
    assert_eq!(station.replace("EXA_R10_NATIVE_STATION=1\0", ""), raw);
    let op = String::from_utf16(&environment(Mode::Operation, dir, "desk").unwrap()).unwrap();
    assert_eq!(op.replace("EXA_R10_NATIVE_OPERATION=1\0", ""), raw);
    let vars = raw
        .strip_suffix("\0\0")
        .unwrap()
        .split('\0')
        .map(|entry| entry.split_once('=').unwrap())
        .collect::<BTreeMap<_, _>>();
    assert_eq!(vars.len(), 16);
    assert_eq!(vars["EXA_R10_ADAPTER"], ADAPTER);
    assert_eq!(vars["EXA_R10_DESKTOP"], "desk");
    assert_eq!(vars["EXA_R10_WINDOW_CHECK"], r"C:\new run\out");
    assert!(!vars.contains_key("PATH"));
    for (key, value) in vars {
        if !key.starts_with("EXA_R10_") && !matches!(key, "SYSTEMROOT" | "WINDIR") {
            assert!(Path::new(value).starts_with(dir.join("user")), "{key}");
        }
    }
}
