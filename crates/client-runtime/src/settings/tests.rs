use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

#[test]
fn key_bindings_round_trip_and_collisions_do_not_break_preferences() {
    use crate::input::{Bindings, Key, ACTIONS};
    let source = "[bindings]\nforward=\"Q\"\nunknown=1\n[input]\nsensitivity=1.25\n";
    let doc = config::Document::parse(source).unwrap();
    let mut values = doc.settings().unwrap();
    assert_eq!(values.bindings.key(Key::W), Key::Q);
    assert!(values.bindings.assign(ACTIONS[1], Key::Q).is_err());
    values.bindings.assign(ACTIONS[1], Key::W).unwrap();
    let saved = doc.encode(&values);
    assert!(saved.contains("unknown=1"));
    assert_eq!(
        config::Document::parse(&saved).unwrap().settings().unwrap(),
        values
    );
    for bad in ["S", "Escape"] {
        let broken = source.replace("Q", bad);
        let restored = config::Document::parse(&broken)
            .unwrap()
            .settings()
            .unwrap();
        assert_eq!(restored.bindings, Bindings::default());
        assert_eq!(restored.sensitivity(), values.sensitivity());
    }
}

fn root() -> PathBuf {
    static ID: AtomicU64 = AtomicU64::new(0);
    let base = option_env!("CARGO_MANIFEST_DIR").map_or_else(
        || {
            std::env::current_exe()
                .unwrap()
                .parent()
                .unwrap()
                .to_owned()
        },
        |dir| Path::new(dir).join("../../target"),
    );
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = base.join(format!(
        "m2b-{}-{stamp}-{}",
        std::process::id(),
        ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&path).unwrap();
    path
}

fn startup(base: &Path, args: &[&str], vars: &[(&str, &str)]) -> Startup {
    Startup::resolve(args, base, Some(base), |k| {
        vars.iter()
            .find(|(name, _)| *name == k)
            .map(|(_, v)| (*v).into())
    })
    .unwrap()
}

fn fixture(text: &str) -> Startup {
    let base = root();
    let app = startup(&base, &[], &[]);
    fs::create_dir(base.join("exa")).unwrap();
    fs::write(&app.paths.settings, text).unwrap();
    app
}

#[test]
fn tutorial_updates_only_the_preference_and_preserves_external_edits() {
    let old = "[video]\r\nfov=79\r\n[interface]\r\nmotion=false ; keep\r\nunknown=[1, 2]\r\n";
    let app = fixture(old);
    let mut file = app.open_settings().unwrap();
    assert!(!file.values.survival_tutorial_complete);
    file.values.set_fov(90.).unwrap();
    let path = &app.paths.settings;
    fs::write(path, "external=true").unwrap();
    assert!(file.save_tutorial_completion().is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "external=true");
    fs::write(path, old).unwrap();
    assert!(file.save_tutorial_completion().unwrap());
    assert!(!file.save_tutorial_completion().unwrap());
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        format!("{old}survival_tutorial_complete=true\r\n")
    );
    let mut reopened = app.open_settings().unwrap();
    assert_eq!(reopened.values.fov(), 79.);
    assert!(!reopened.values.motion);
    assert!(reopened.values.survival_tutorial_complete);
    reopened.values.motion = true;
    assert!(reopened.save().unwrap());
    assert_eq!(app.open_settings().unwrap().values, reopened.values);
}

#[test]
fn defaults_do_not_write_on_open_or_resize() {
    let base = root();
    let app = startup(
        &base,
        &[],
        &[
            ("EXA_CERT_PATH", "server-output.der"),
            ("EXA_GAME_MODE", "survival"),
        ],
    );
    assert_eq!(app.launch.mode, Mode::Menu);
    assert_eq!(app.launch.name, "Explorer");
    assert_eq!(app.launch.server, "127.0.0.1:9876");
    assert_eq!(app.launch.certificate, base.join("save/server.cert.der"));
    assert_eq!(app.paths.world(false), Path::new("save/world3d.bin"));
    assert_eq!(
        app.paths.world(true),
        Path::new("save/survival/world3d.bin")
    );
    let s = app.open_settings().unwrap().values;
    assert_eq!(s.preset(), Preset::High);
    assert!(s.motion && s.ui_sound && !s.fullscreen);
    assert_eq!((s.fov(), s.sensitivity(), s.world_gain()), (72.0, 1.0, 0.7));
    for (w, h, f) in [
        (0, 0, 1.25),
        (800, 500, 1.25),
        (1280, 720, 800.0 / 720.0),
        (1152, 900, 1.0 / 0.9),
        (1280, 800, 1.0),
        (2560, 1600, 1.0),
    ] {
        assert!((s.scale.factor(w, h) - f).abs() < 0.00001);
        assert_eq!(UiScale::Percent100.factor(w, h), 1.0);
        assert_eq!(UiScale::Percent110.factor(w, h), 1.1);
        assert_eq!(UiScale::Percent125.factor(w, h), 1.25);
    }
    assert_eq!(fs::read_dir(base).unwrap().count(), 0);
}

#[test]
fn launch_modes_capture_and_overrides() {
    let base = root();
    let app = startup(
        &base,
        &[
            "--",
            "--connect",
            "--server",
            "[::1]:1234",
            "--name",
            "甲",
            "--name",
            "乙",
            "--cert",
            "本次.der",
            "--fov",
            "132",
            "--yaw",
            "-90",
            "--lighting",
            "direct",
            "--capture",
            "入场.png",
            "--capture-frames",
            "9999",
        ],
        &[],
    );
    assert_eq!(app.launch.mode, Mode::Multiplayer);
    assert!(app.launch.name == "乙", "Wrong player name");
    assert_eq!(app.launch.server, "[::1]:1234");
    assert!(
        app.launch.certificate == Path::new("本次.der"),
        "Certificate path changed"
    );
    assert_eq!(app.launch.yaw_radians, -std::f64::consts::FRAC_PI_2);
    assert!(
        app.launch.capture
            == Some(Capture {
                path: "入场.png".into(),
                frames: 4096,
                wait_for_world: true
            }),
        "Wrong capture path or limits"
    );
    let s = app.open_settings().unwrap().values;
    assert_eq!(s.fov(), 100.0);
    assert!(!s.quality().gi);
    assert_eq!(s.preset(), Preset::Custom);
    let menu = Launch::parse(["--capture", "菜单.png"], &base)
        .unwrap()
        .capture
        .unwrap();
    assert!(!menu.wait_for_world);
    assert_eq!(menu.frames, 64);
    let demo = Launch::parse(
        [
            "--demo",
            "--demo",
            "--capture",
            "-demo.png",
            "--capture-frames",
            "-1",
        ],
        &base,
    )
    .unwrap();
    assert_eq!(demo.mode, Mode::Demo);
    let capture = demo.capture.unwrap();
    assert_eq!(capture.frames, 1);
    assert_eq!(capture.path, Path::new("-demo.png"));
    assert_eq!(
        Launch::parse(["--singleplayer"], &base).unwrap().mode,
        Mode::Sandbox
    );
    assert_eq!(
        Launch::parse(["--survival", "--singleplayer"], &base)
            .unwrap()
            .mode,
        Mode::Survival
    );
    assert_eq!(fs::read_dir(base).unwrap().count(), 0);
}

#[test]
fn reject_conflicting_or_incomplete_arguments() {
    for args in [
        &["--demo", "--singleplayer"][..],
        &["--connect", "--demo"],
        &["--singleplayer", "--connect"],
        &["--survival"],
        &["--cert"],
        &["--name", "--connect"],
        &["--name", "   "],
        &["--name=player"],
        &["--demo", "--"],
        &["--yaw", "NaN", "--yaw", "90"],
        &["--lighting", "unknown"],
        &["--fov", "NaN"],
        &["--yaw", "inf"],
        &["--capture-frames", "ten"],
        &["--typo"],
    ] {
        assert!(Launch::parse(args, Path::new("")).is_err(), "{args:?}");
    }
}

#[test]
fn settings_and_design_use_only_the_current_user_directory() {
    let base = root();
    let old = base.join("Dungeon 3D");
    let new = base.join("exa");
    for dir in [&old, &new] {
        fs::create_dir(dir).unwrap();
    }
    fs::write(old.join("settings.cfg"), "[video]\nfov=88").unwrap();
    fs::write(old.join("column-design.json"), "旧设计").unwrap();
    let resolve = || startup(&base, &[], &[]).paths;
    assert_eq!(resolve().settings, new.join("settings.cfg"));
    assert_eq!(resolve().column_design, new.join("column-design.json"));
    fs::write(new.join("column-design.json"), "新设计").unwrap();
    assert_eq!(resolve().column_design, new.join("column-design.json"));
    let mut file = startup(&base, &[], &[]).open_settings().unwrap();
    file.values.fullscreen = true;
    file.save().unwrap();
    assert!(fs::read_to_string(new.join("settings.cfg"))
        .unwrap()
        .contains("fullscreen=true"));
    assert_eq!(
        fs::read_to_string(old.join("settings.cfg")).unwrap(),
        "[video]\nfov=88"
    );
    fs::remove_file(new.join("settings.cfg")).unwrap();
    fs::create_dir(new.join("settings.cfg")).unwrap();
    assert_eq!(resolve().settings, new.join("settings.cfg"));
    assert!(startup(&base, &[], &[]).open_settings().is_err());
    assert!(
        fs::read_to_string(new.join("column-design.json")).unwrap() == "新设计",
        "Existing design was overwritten"
    );
}

#[test]
fn only_exa_environment_names_are_used() {
    let base = root();
    let app = startup(
        &base,
        &[],
        &[
            ("CDDA_SETTINGS_PATH", "old.cfg"),
            ("EXA_SETTINGS_PATH", ""),
            ("CDDA_SAVE_PATH", "old.bin"),
            ("EXA_SAVE_PATH", ""),
            ("CDDA_COLUMN_DESIGN_PATH", "old.json"),
            ("EXA_COLUMN_DESIGN_PATH", "new.json"),
        ],
    );
    assert_eq!(app.paths.settings, base.join("exa/settings.cfg"));
    assert_eq!(app.paths.column_design, Path::new("new.json"));
    assert_eq!(app.paths.save_override, None);
    let vars = [("CDDA_SAVE_PATH", "shared.bin")];
    let legacy = Startup::resolve(["--singleplayer"], &base, Some(&base), |k| {
        vars.iter()
            .find(|(name, _)| *name == k)
            .map(|(_, v)| (*v).into())
    })
    .unwrap();
    assert_eq!(legacy.paths.settings, base.join("exa/settings.cfg"));
    assert_eq!(
        legacy.paths.column_design,
        base.join("exa/column-design.json")
    );
    assert_eq!(
        legacy.paths.world(true),
        Path::new("save/survival/world3d.bin")
    );
    assert_eq!(legacy.paths.world(false), Path::new("save/world3d.bin"));
}

#[test]
fn legacy_custom_values_survive_all_presets_and_reopen() {
    let orig = "[video]\nquality=\"high\"\nantialiasing=\"taa\"\ngi=false\nfov=83\n[input]\nsensitivity=1.5\n[audio]\nworld_volume=41\nworld_muted=true\n[other]\nkeep=17";
    let app = fixture(orig);
    let mut f = app.open_settings().unwrap();
    assert_eq!(f.values.preset(), Preset::Custom);
    assert_eq!(fs::read_to_string(&app.paths.settings).unwrap(), orig);
    for (preset, aa, gi, distance, density) in [
        (Preset::Low, Antialiasing::Fxaa, false, 48, 0.25),
        (Preset::Medium, Antialiasing::Msaa2, true, 72, 0.5),
        (Preset::High, Antialiasing::Msaa4, true, 100, 1.0),
        (Preset::Ultra, Antialiasing::Msaa4, true, 144, 1.0),
    ] {
        f.values.select(preset);
        assert!(f.save().unwrap());
        f = app.open_settings().unwrap();
        assert_eq!(f.values.preset(), preset);
        let q = f.values.quality();
        assert_eq!(
            (
                q.antialiasing,
                q.gi,
                q.shadow.distance(),
                q.particles.density()
            ),
            (aa, gi, distance, density)
        );
        assert_eq!(
            q.shadow.cascades(),
            if distance < 100 { (2, 0.25) } else { (4, 0.1) }
        );
    }
    f.values.select(Preset::Custom);
    let custom = f.values.quality();
    assert_eq!(custom.antialiasing, Antialiasing::Taa);
    assert!(!custom.gi);
    assert_eq!(
        (
            f.values.fov(),
            f.values.sensitivity(),
            f.values.world_volume()
        ),
        (83.0, 1.5, 41.0)
    );
    assert_eq!(f.values.world_gain(), 0.0);
    assert!(fs::read_to_string(&app.paths.settings)
        .unwrap()
        .contains("keep=17"));
    f.values.customize(Quality::HIGH);
    f.save().unwrap();
    assert_eq!(app.open_settings().unwrap().values.preset(), Preset::Custom);
}

#[test]
fn first_custom_inherits_active_and_saved_types_match_configfile() {
    let app = startup(&root(), &[], &[]);
    let mut f = app.open_settings().unwrap();
    f.values.select(Preset::Medium);
    let medium = f.values.quality();
    f.values.select(Preset::Custom);
    assert_eq!(f.values.quality(), medium);
    f.values.scale = UiScale::Percent125;
    f.values.motion = false;
    f.values.ui_sound = false;
    f.values.fullscreen = true;
    f.values.customize(Quality {
        antialiasing: Antialiasing::Off,
        ..medium
    });
    assert!(f.save().unwrap());
    let saved = fs::read_to_string(&app.paths.settings).unwrap();
    for expected in [
        "scale_percent=125",
        "motion=false",
        "ui_sound=false",
        "world_volume=70.0",
        "sensitivity=1.0",
        "fov=72.0",
        "quality=\"custom\"",
        "gi=true",
        "antialiasing=\"off\"",
        "shadow=1",
        "particles=1",
        "fullscreen=true",
    ] {
        assert!(saved.lines().any(|line| line == expected), "{expected}");
    }
    let mut reopened = app.open_settings().unwrap();
    assert_eq!(reopened.values, f.values);
    assert!(!reopened.save().unwrap());
}

#[test]
fn quality_fallback_and_slider_limits() {
    let app = fixture("[video]\nshadow=1.0\nparticles=-1\ngi=0\nantialiasing=\"bad\"\nfov=12\n[interface]\nscale_percent=999\n[input]\nsensitivity=3\n[audio]\nworld_volume=-10");
    let mut s = app.open_settings().unwrap().values;
    assert_eq!(s.preset(), Preset::High);
    assert_eq!(s.scale, UiScale::Auto);
    assert_eq!(
        (s.fov(), s.sensitivity(), s.world_volume()),
        (55.0, 2.0, 0.0)
    );
    s.set_sensitivity(1.04).unwrap();
    assert_eq!(s.sensitivity(), 1.05);
    s.set_sensitivity(-4.0).unwrap();
    s.set_world_volume(101.0).unwrap();
    s.set_fov(83.6).unwrap();
    assert!(s.set_fov(f64::NAN).is_err());
    assert_eq!(
        (s.fov(), s.sensitivity(), s.world_volume()),
        (84.0, 0.5, 100.0)
    );
}

#[test]
fn unknown_multiline_fields_and_comments_survive_audio_changes() {
    let unknown = "future={\r\n\"nested\": [Vector2(1,2), \"escaped\\\";[]\"],\r\n\"text\": \"line\r\n[video]\r\nfov=99\"\r\n} ; keep\r\n";
    let app = fixture(&format!("\u{feff}[audio]\r\nworld_volume=41\r\nworld_muted=true\r\n[video]\r\n{unknown}fov = 80 ; 视野"));
    let mut f = app.open_settings().unwrap();
    f.values.set_fov(90.0).unwrap();
    f.values.world_muted = false;
    f.values.set_world_volume(90.0).unwrap();
    assert!(f.values.world_gain() > 0.);
    f.save().unwrap();
    let next = fs::read_to_string(&app.paths.settings).unwrap();
    assert!(next.contains(unknown));
    assert!(
        next.contains("fov = 90.0 ; 视野\r\n"),
        "Field of view comment or line ending changed"
    );
    let reopened = app.open_settings().unwrap().values;
    assert!(!reopened.world_muted);
    assert_eq!(reopened.world_volume(), 90.0);
    assert_eq!(reopened.fov(), 90.0);
}

#[test]
fn malformed_files_are_diagnosed_without_replacement() {
    for text in [
        "[video",
        "[audio]\0",
        "[input]\nsensitivity=NaN",
        "[audio]\nworld_volume=inf",
        "[video]\nfov",
        "[video]\nfov=NaN",
        "[video]\nfov=\"72\"",
        "[video]\ngi=tru",
        "[custom_quality]\nantialiasing=\"msaa4\" trailing",
        "[audio]\nui_sound=10",
        "[video]\nfov=60\nfov=70",
        "[other]\nx=[1,2",
        "[other]\nx=\"unterminated",
        "[other]\nx=; empty",
    ] {
        let app = fixture(text);
        let e = app.open_settings().unwrap_err();
        let message = e.to_string();
        assert!(message.starts_with("Cannot parse settings (") && message.contains("settings.cfg"));
        assert!(message.rsplit_once("): ").unwrap().1.is_ascii());
        assert_eq!(fs::read_to_string(&app.paths.settings).unwrap(), text);
    }
    let app = fixture("");
    fs::write(&app.paths.settings, [0xff, 0xfe]).unwrap();
    let error = app.open_settings().unwrap_err();
    assert!(error.to_string().starts_with("Cannot read settings ("));
    assert_eq!(fs::read(&app.paths.settings).unwrap(), [0xff, 0xfe]);
}

#[test]
fn failed_save_preserves_external_edit_cleans_temp_and_can_retry() {
    let app = fixture("[video]\nfov=70");
    let mut f = app.open_settings().unwrap();
    f.values.set_fov(90.0).unwrap();
    fs::write(&app.paths.settings, "other=42").unwrap();
    let error = f.save().unwrap_err();
    assert!(error.to_string().starts_with("Cannot save settings ("));
    assert!(error
        .to_string()
        .ends_with("file changed externally, reopen settings"));
    let e = save_feedback(&error);
    assert!(
        e.contains("文件已在别处修改，请重新打开设置"),
        "Missing retry guidance"
    );
    assert!(
        e.contains("保存设置失败") && e.contains("settings.cfg"),
        "Missing settings failure or file name"
    );
    assert_eq!(fs::read_to_string(&app.paths.settings).unwrap(), "other=42");
    assert_eq!(
        fs::read_dir(app.paths.settings.parent().unwrap())
            .unwrap()
            .count(),
        1
    );
    fs::write(&app.paths.settings, "[video]\nfov=70").unwrap();
    assert!(f.save().unwrap());
    assert_eq!(app.open_settings().unwrap().values.fov(), 90.0);
}

#[test]
fn user_directory_and_overrides_use_only_injected_environment() {
    let base = root();
    let (variable, data) = if cfg!(windows) {
        ("APPDATA", base.clone())
    } else if cfg!(target_os = "macos") {
        ("HOME", base.join("Library/Application Support"))
    } else {
        ("XDG_DATA_HOME", base.clone())
    };
    let app = Startup::resolve(["--demo"], &base, None, |key| match key {
        k if k == variable => Some(base.clone().into()),
        "EXA_SAVE_PATH" => Some("current.bin".into()),
        "EXA_IDENTITY_PATH" => panic!("settings must not read player identity"),
        _ => None,
    })
    .unwrap();
    assert_eq!(app.paths.settings, data.join("exa/settings.cfg"));
    assert_eq!(app.paths.column_design, data.join("exa/column-design.json"));
    assert_eq!(app.paths.world(true), Path::new("current.bin"));
    assert!(Startup::resolve(["--demo"], &base, None, |_| None).is_err());
    // Real process lookup must match the injected environment without opening user files.
    let process = exa_client_session::identity::user_data_dir();
    let expected = Startup::resolve(["--demo"], &base, None, |key| {
        (!key.starts_with("EXA_"))
            .then(|| std::env::var_os(key))
            .flatten()
    });
    assert_eq!(
        process.map(|p| p.join("exa/settings.cfg")),
        expected.ok().map(|app| app.paths.settings)
    );
    assert!(!data.join("exa").exists());
}

#[cfg(windows)]
#[test]
fn windows_denied_rename_preserves_original_for_retry() {
    use std::os::windows::fs::OpenOptionsExt;
    let original = "[audio]\nui_sound=false";
    let app = fixture(original);
    let mut file = app.open_settings().unwrap();
    file.values.ui_sound = true;
    // Share reads and writes without deletion to simulate another program holding the replacement target.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&app.paths.settings)
        .unwrap();
    let err = file.save().unwrap_err();
    assert!(
        err.to_string().starts_with("Cannot save settings (")
            && save_feedback(&err).contains("保存设置失败"),
        "Missing settings save failure"
    );
    assert_eq!(fs::read_to_string(&app.paths.settings).unwrap(), original);
    drop(held);
    assert!(file.save().unwrap());
    assert!(app.open_settings().unwrap().values.ui_sound);
}
