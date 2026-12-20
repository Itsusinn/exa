//! D2b3a. B2 supplies camera/input only. Never enter comparison::verify.
use super::*;
use exa_render_scene::sha256;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

const PROFILE: &str = "r10-live-r6-v1";
#[path = "live_audit.rs"]
mod live_audit;

fn options(args: &[String]) -> Result<(&str, &str, &str, bool)> {
    let [input, sha, tag, rest @ ..] = args else {
        bail!("--live PACKAGE SHA256 NEW_32_HEX_ID capture|no-readback --sample")
    };
    ensure!(
        tag.len() == 32 && tag.bytes().all(|c| c.is_ascii_hexdigit()),
        "expected new run ID"
    );
    let sample = match rest {
        [mode] if mode == "capture" => false,
        [mode, s] if mode == "no-readback" && s == "--sample" => true,
        _ => bail!("live accepts capture or no-readback --sample only"),
    };
    Ok((input, sha, tag, sample))
}

fn route(p: &Package) -> Result<Value> {
    let m = p.manifest();
    ensure!(m.viewport == [1280, 800], "unexpected viewport");
    let rows = m
        .frames
        .iter()
        .filter(|f| f.name == "targets" || f.name == "mine" || f.edit.is_some())
        .collect::<Vec<_>>();
    let [start, a, b] = rows.as_slice() else {
        bail!("expected two target edits")
    };
    ensure!(
        start.name == "targets" && start.edit.is_none(),
        "missing start"
    );
    for (f, x) in [a, b].into_iter().zip([15, 16]) {
        let edit = f.edit.as_ref().context("missing edit")?;
        ensure!(
            f.name == "mine"
                && edit.voxel == [x, 108, 8]
                && edit.before == 7
                && edit.after == 0
                && f.session == start.session
                && f.eye == start.eye,
            "not A2 sandbox route"
        );
    }
    ensure!(rows.iter().all(|f| f.fov_y_deg == 72.), "unexpected FOV");
    let steps = rows
        .iter()
        .map(|f| {
            json!({
                "tick":f.tick,"sim_tick":f.sim_tick,"authority_tick":f.authority_tick,
                "eye":f.eye,"yaw":f.yaw,"pitch":f.pitch,"fov":f.fov_y_deg,"edit":f.edit
            })
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"profile":PROFILE,"fingerprint":p.fingerprint(),"geometry_sha256":m.geometry_sha256,"steps":steps}),
    )
}

pub(super) fn run(args: &[String]) -> Result<()> {
    let (input, sha, tag, sample) = options(args)?;
    let adapter = env::var("EXA_R10_ADAPTER").context("set full EXA_R10_ADAPTER")?;
    ensure!(!adapter.trim().is_empty(), "missing hardware adapter");
    let p = Package::open_expected(input, sha)?;
    let route = route(&p)?;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let project = repo.join("godot").canonicalize()?;
    let target = repo.join("target");
    use std::os::windows::fs::MetadataExt;
    ensure!(
        target.symlink_metadata()?.file_attributes() & 0x400 == 0,
        "redirected target"
    );
    let dir = target.join(format!("r10-live-{tag}"));
    let user = dir.join("user");
    let out = dir.join("out");
    let dll = fs::read(project.join("bin/debug/exa_godot.dll"))?;
    ensure!(
        !dll.is_empty()
            && dll == fs::read(target.join("debug/exa_godot.dll"))?
            && project.join(".godot/extension_list.cfg").is_file()
            && project.join("tests/r10_live.gd").is_file()
            && project.join("scenes/main.tscn").is_file(),
        "require matching debug DLL and imported project"
    );
    let engine = PathBuf::from(env::var_os("GODOT_BIN").context("GODOT_BIN")?).canonicalize()?;
    ensure!(
        engine.file_name() == Some("Godot_v4.7.2-stable_mono_win64.exe".as_ref()),
        "unexpected Godot"
    );
    let console = engine.with_file_name("Godot_v4.7.2-stable_mono_win64_console.exe");
    let mode = if sample {
        "live-no-readback"
    } else {
        "live-capture"
    };
    let host = host(
        "godot",
        if sample { "no-readback" } else { "capture" },
        path(&console)?,
    )?;
    let exe = path(&host.exe)?;
    let desktop = native::random_name()?;
    let block = environment(&user, &adapter, &desktop)?;
    let log = dir.join("engine.log");
    let bytes = serde_json::to_vec_pretty(&route)?;
    let hash = sha256(&bytes);
    let args = [
        exe,
        "--path",
        path(&project)?,
        "--windowed",
        "--resolution",
        "1280x800",
        "--rendering-method",
        "forward_plus",
        "--rendering-driver",
        "vulkan",
        "--disable-vsync",
        "--max-fps",
        "120",
        "--audio-driver",
        "Dummy",
        "--log-file",
        path(&log)?,
        "--script",
        "res://tests/r10_live.gd",
        "--",
        path(&dir)?,
        &hash,
        mode,
    ];
    let cmd = command(&args)?;
    // The fixed, separately linked CPU helper owns creation and post-exit
    // validation. No existing directory (including a failed run) is accepted.
    let mut helper = Command::new(target.join("debug/examples/live_world.exe"))
        .arg(tag)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut pipe = helper.stdin.take().unwrap();
    let mut ready = String::new();
    BufReader::new(helper.stdout.take().unwrap()).read_line(&mut ready)?;
    if ready.trim() != "ready" {
        drop(pipe);
        bail!("fixture failed: {}", helper.wait()?);
    }
    println!("{}", dir.display());
    let mut report = json!({"host":"godot","profile":PROFILE,"mode":mode,"desktop":desktop,"command":args,"run":path(&dir)?,"adapter":adapter,
        "timeout_seconds":native::LIMIT,"timeout":false,"exit":null,"stdout":"stdout.log","result":"out/result.json","passed":false,
        "fingerprint":sha,"geometry_sha256":p.manifest().geometry_sha256,"route_sha256":hash,"dll_sha256":sha256(&dll)});
    let status = (|| -> Result<()> {
        File::create_new(dir.join("route.json"))?.write_all(&bytes)?;
        File::create_new(dir.join("launch.log"))?
            .write_all(format!("{desktop} {cmd}\n").as_bytes())?;
        let mut monitor = sample.then(|| sampling::Monitor::new(&adapter));
        let launched = native::run(
            exe,
            &cmd,
            &desktop,
            &block,
            &dir,
            &mut report,
            monitor.as_mut(),
        );
        if let Some(monitor) = monitor {
            let mut evidence = monitor.finish(&report, &p);
            evidence["scope"] = json!("Godot + game + in-process authority");
            report["sampling"] = json!({"file":"resources.json","available":evidence["available"]});
            serde_json::to_writer(File::create_new(dir.join("resources.json"))?, &evidence)?;
        }
        launched?;
        writeln!(pipe, "audit")?;
        Ok(())
    })();
    drop(pipe);
    let disk = helper.wait()?;
    let status = status.and_then(|()| {
        ensure!(disk.success(), "disk verification failed");
        ensure!(
            !sample || report["sampling"]["available"] == true,
            "incomplete sample"
        );
        for name in ["engine.log", "stdout.log"] {
            let text = fs::read_to_string(dir.join(name))?;
            ensure!(
                text.contains("R10_LIVE PASS")
                    && !text.contains("ERROR:")
                    && !text.contains("SCRIPT ERROR"),
                "inspect {name}"
            );
        }
        let r = records::result(&out)?;
        records::fields(
            &r,
            &json!({
                "profile":PROFILE,"mode":mode,"fingerprint":sha,"passed":true,
                "pid":report["window_pid"],"desktop":desktop,"route_sha256":hash
            }),
        )?;
        records::fields(
            &r["graphics"],
            &json!({
                "adapter":adapter,"max_fps":120,"viewport":[1280,800],"driver":"vulkan",
                "method":"forward_plus","audio":"Dummy","vsync":0,"msaa":2
            }),
        )?;
        let ports = report["loopback_udp_ports"]
            .as_array()
            .context("no loopback authority")?;
        ensure!(
            ports.len() == 2 && ports.iter().all(|v| v.as_u64().is_some_and(|n| n > 0)),
            "expected two fresh loopback authority bindings"
        );
        let settings = fs::read_to_string(user.join("settings.cfg"))?;
        for line in [
            "gi=true",
            "quality=\"high\"",
            "antialiasing=\"msaa4\"",
            "fov=72.0",
        ] {
            ensure!(settings.lines().any(|s| s == line), "settings: {line}");
        }
        let audit = live_audit::verify(&out, &r, sample, &route)?;
        serde_json::to_writer_pretty(File::create_new(dir.join("audit.json"))?, &audit)?;
        Ok(())
    });
    save(&dir.join("launch.json"), &mut report, &status)?;
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exclusive_options() {
        let tag = "0123456789abcdef0123456789abcdef";
        for tail in [
            "capture --sample",
            "no-readback",
            "capture --bench",
            "--godot-quality",
            "no-readback --sample --sample",
            "capture godot capture x",
        ] {
            let args = format!("package sha {tag} {tail}")
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>();
            assert!(options(&args).is_err());
        }
        assert!(options(&["package", "sha", "../save", "capture"].map(String::from)).is_err());
        assert!(options(&["package", "sha", tag, "capture"].map(String::from)).is_ok());
    }
}
