use super::*;

#[test]
fn native_mode_never_accepts_paths_or_extra_options() {
    let id = "deadc0de".repeat(4);
    for mode in [
        Mode::Demo,
        Mode::Menu,
        Mode::World,
        Mode::Industry,
        Mode::Horizon,
    ] {
        assert_eq!(tag(mode, std::slice::from_ref(&id)).unwrap(), id);
        assert!(tag(mode, &[]).is_err());
        assert_eq!(tag(mode, &[id.to_uppercase()]).is_ok(), mode == Mode::Demo);
        assert!(tag(mode, &[id.clone(), "--native-menu".into()]).is_err());
    }
    for invalid in [
        String::new(),
        "a".repeat(31),
        "a".repeat(33),
        "g".repeat(32),
        format!("..\\{}", &id[3..]),
        format!("C:/{}", &id[3..]),
        format!("{}:", &id[1..]),
        "--demo".into(),
    ] {
        for mode in [
            Mode::Demo,
            Mode::Menu,
            Mode::World,
            Mode::Industry,
            Mode::Horizon,
        ] {
            assert!(tag(mode, std::slice::from_ref(&invalid)).is_err());
            assert!(tag(mode, &[id.clone(), invalid.clone()]).is_err());
        }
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
            "features":["default","desktop","mcp","window-check"], "profile":{"test":false},
            "manifest_path":repo.join(r"crates\native-desktop\Cargo.toml"), "executable":exe
        },
        "sha256":sha256(bytes)
    });
    check_build(Mode::Demo, &build, repo, &exe, bytes).unwrap();
    for (mode, profile) in [
        (Mode::Menu, menu::PROFILE),
        (Mode::World, world::PROFILE),
        (Mode::Industry, industry::PROFILE),
        (Mode::Horizon, horizon::PROFILE),
    ] {
        assert!(check_build(mode, &build, repo, &exe, bytes).is_err());
        let data = format!("MZ-focus-left-motion-W-{profile}");
        let mut both = build.clone();
        both["sha256"] = json!(sha256(data.as_bytes()));
        check_build(mode, &both, repo, &exe, data.as_bytes()).unwrap();
        for other in [Mode::Menu, Mode::World, Mode::Horizon, Mode::Industry] {
            if other != mode {
                assert!(check_build(other, &both, repo, &exe, data.as_bytes()).is_err());
            }
        }
    }
    assert!(check_build(Mode::Demo, &build, repo, &exe, b"MZ-replaced").is_err());
    let mut ordinary = build.clone();
    ordinary["sha256"] = json!(sha256(b"MZ-ordinary"));
    assert!(check_build(Mode::Demo, &ordinary, repo, &exe, b"MZ-ordinary").is_err());
    for (key, value) in [
        ("/artifact/features", json!(["default", "desktop"])),
        (
            "/artifact/features",
            json!(["default", "desktop", "window-check"]),
        ),
        ("/artifact/executable", json!(r"C:\other\exa.exe")),
        ("/artifact/manifest_path", json!(r"C:\other\Cargo.toml")),
        ("/artifact/target/name", json!("exa-server")),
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
    for (mode, name) in [
        (Mode::Menu, "MENU"),
        (Mode::World, "WORLD"),
        (Mode::Industry, "INDUSTRY"),
        (Mode::Horizon, "HORIZON"),
    ] {
        let env = String::from_utf16(&environment(mode, dir, "desk").unwrap()).unwrap();
        assert_ne!(env, raw);
        assert_eq!(env.replace(&format!("EXA_R10_NATIVE_{name}=1\0"), ""), raw);
    }
    let vars = raw
        .strip_suffix("\0\0")
        .unwrap()
        .split('\0')
        .map(|entry| entry.split_once('=').unwrap())
        .collect::<BTreeMap<_, _>>();
    assert_eq!(vars.len(), 18);
    assert_eq!(vars["EXA_MCP"], "1");
    assert_eq!(vars["EXA_MCP_ROOT"], dir.to_str().unwrap());
    assert_eq!(vars["EXA_R10_ADAPTER"], ADAPTER);
    assert_eq!(vars["EXA_R10_DESKTOP"], "desk");
    assert_eq!(vars["EXA_R10_WINDOW_CHECK"], r"C:\new run\out");
    assert!(!vars.contains_key("PATH"));
    for (key, value) in vars {
        if !key.starts_with("EXA_R10_")
            && !matches!(key, "SYSTEMROOT" | "WINDIR" | "EXA_MCP" | "EXA_MCP_ROOT")
        {
            assert!(Path::new(value).starts_with(dir.join("user")), "{key}");
        }
    }
}
