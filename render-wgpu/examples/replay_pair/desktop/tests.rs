use super::*;

#[test]
fn native_mode_never_accepts_paths_or_replay_options() {
    let id = "deadc0de".repeat(4);
    assert_eq!(tag(std::slice::from_ref(&id)).unwrap(), id);
    assert!(tag(&[]).is_err());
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
        assert!(tag(std::slice::from_ref(&invalid)).is_err());
        assert!(tag(&[id.clone(), invalid]).is_err());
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
    check_build(&build, repo, &exe, bytes).unwrap();
    assert!(check_build(&build, repo, &exe, b"MZ-replaced").is_err());
    let mut ordinary = build.clone();
    ordinary["sha256"] = json!(sha256(b"MZ-ordinary"));
    assert!(check_build(&ordinary, repo, &exe, b"MZ-ordinary").is_err());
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
        assert!(check_build(&bad, repo, &exe, bytes).is_err(), "{key}");
    }
}

#[test]
fn isolated_environment_has_no_inherited_paths_or_game_settings() {
    let dir = Path::new(r"C:\new run");
    let raw = String::from_utf16(&environment(dir, "desk").unwrap()).unwrap();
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
