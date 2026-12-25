//! Short and long R6 live runs. B2 supplies camera/input only. Never enter comparison::verify.
use super::*;
use exa_render_scene::sha256;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

const LONG: &str = "r10-live-r6-long-v1";
const PROFILE: &str = "r10-live-r6-v1";
#[path = "live_audit.rs"]
mod live_audit;
#[path = "live_report.rs"]
pub(super) mod report;

struct Options<'a> {
    input: &'a str,
    sha: &'a str,
    tag: &'a str,
    long: bool,
    capture: bool,
    sample: bool,
}
fn options(args: &[String]) -> Result<Options<'_>> {
    let [input, sha, tag, rest @ ..] = args else {
        bail!("--live PACKAGE SHA256 NEW_32_HEX_ID [--long] capture|no-readback [--sample]")
    };
    ensure!(
        tag.len() == 32 && tag.bytes().all(|c| c.is_ascii_hexdigit()),
        "expected new run ID"
    );
    let long = rest.first().is_some_and(|v| v == "--long");
    let (capture, sample) = match &rest[usize::from(long)..] {
        [mode] if mode == "capture" => (true, false),
        [mode] if long && mode == "no-readback" => (false, false),
        [mode, flag] if mode == "no-readback" && flag == "--sample" => (false, true),
        _ => bail!("invalid live mode"),
    };
    Ok(Options {
        input,
        sha,
        tag,
        long,
        capture,
        sample,
    })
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

fn tour(p: &Package) -> Result<Value> {
    let mut input = route(p)?;
    let mut waypoints = BTreeMap::new();
    let mut motion = Vec::new();
    for f in &p.manifest().frames {
        let row = json!({"name":f.name,"tick":f.tick,"eye":f.eye,"pitch":f.pitch,"yaw":f.yaw,"fov":f.fov_y_deg,
            "sim_tick":f.sim_tick,"authority_tick":f.authority_tick,"epoch":f.network_epoch,"center":f.center,"session":f.session});
        if f.name == "flight" {
            motion.push(row);
        } else if f.name != "mine" {
            waypoints.insert(&f.name, row);
        }
    }
    input["profile"] = json!(LONG);
    input["sites"] = json!(waypoints);
    input["motion"] = json!(motion);
    validate_tour(&input)?;
    Ok(input)
}

fn validate_tour(input: &Value) -> Result<()> {
    let sites = &input["sites"];
    let check = |row: &Value, eye: [f64; 3], yaw: f64, pitch: f64| -> Result<()> {
        for (value, want) in row["eye"]
            .as_array()
            .context("eye")?
            .iter()
            .zip(eye)
            .chain([(&row["yaw"], yaw), (&row["pitch"], pitch)])
        {
            ensure!(
                (value.as_f64().context("pose")? - want).abs() < 0.001,
                "wrong A2 pose"
            );
        }
        ensure!(
            row["eye"].as_array().unwrap().len() == 3 && row["fov"].as_f64() == Some(72.),
            "wrong A2 view"
        );
        Ok(())
    };
    let forest = [-191.5, 54.58, 0.5];
    for name in ["forest-near", "forest"] {
        check(&sites[name], forest, 0.336675, -0.258373)?;
    }
    check(&sites["aerial"], [-191.5, 163., 0.5], 0.336675, -0.033023)?;
    check(&sites["takeoff"], forest, 0., -0.55)?;
    let mut prev = forest[0];
    for row in input["motion"].as_array().context("motion")? {
        let x = row["eye"][0].as_f64().context("motion x")?;
        ensure!(
            row["center"] == json!([(x / 16.).floor() as i64, 0]),
            "wrong flight center"
        );
        ensure!(x < prev && prev - x < 1., "wrong strafe");
        check(row, [x, forest[1], forest[2]], 0., -0.55)?;
        prev = x;
    }
    ensure!((-256.0..-240.0).contains(&prev), "four crossings required");
    ensure!(
        sites["landing"]["center"] == json!([-16, 0]),
        "wrong landing center"
    );
    check(&sites["landing"], [prev, forest[1], forest[2]], 0., -0.55)?;
    check(&sites["mountain"], [192.5, 92.58, 0.5], 0., -0.65)?;
    check(&sites["cave"], [328.5, 15.58, 327.5], 0., 0.)?;
    check(
        &sites["castle"],
        [-370.5, 35.58, 201.5],
        -std::f64::consts::FRAC_PI_2,
        -0.08,
    )?;
    check(&sites["gallery"], [64.5, 111.58, 32.5], 0., -0.3)?;
    // A2 may receive a different height on reconnection, after gravity has
    // resumed. Only the horizontal destination and view are route invariants.
    let reconnect = &sites["reconnected"];
    let y = reconnect["eye"][1].as_f64().context("reconnect height")?;
    check(reconnect, [16., y, 11.5], 0., -0.34)?;
    let target = [16., 109.58, 11.5];
    check(&sites["targets"], target, 0., -0.34)?;
    for (i, yaw) in [(1, -0.165149), (2, 0.165149)] {
        check(&input["steps"][i], target, yaw, -0.341213)?;
    }
    Ok(())
}

pub(super) fn run(args: &[String]) -> Result<()> {
    let Options {
        input,
        sha,
        tag,
        long,
        capture,
        sample,
    } = options(args)?;
    let adapter = env::var("EXA_R10_ADAPTER").context("set full EXA_R10_ADAPTER")?;
    ensure!(!adapter.trim().is_empty(), "missing hardware adapter");
    let p = Package::open_expected(input, sha)?;
    let route = if long { tour(&p)? } else { route(&p)? };
    let profile = &route["profile"];
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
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
    let mode = match (long, capture) {
        (true, true) => "live-long-capture",
        (true, false) => "live-long-no-readback",
        (false, true) => "live-capture",
        (false, false) => "live-no-readback",
    };
    let host = host(
        "godot",
        if !capture { "no-readback" } else { "capture" },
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
    let mut report = json!({"host":"godot","profile":profile,"mode":mode,"desktop":desktop,"command":args,"run":path(&dir)?,"adapter":adapter,
        "timeout_seconds":native::limit(profile),"timeout":false,"exit":null,"stdout":"stdout.log","result":"out/result.json","passed":false,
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
                "profile":profile,"mode":mode,"fingerprint":sha,"passed":true,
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
        if long && sample {
            verify_sample(
                &records::parse(&fs::read_to_string(dir.join("resources.json"))?)?,
                &report,
            )?;
        }
        let audit = live_audit::verify(&out, &r, !capture, &route)?;
        serde_json::to_writer_pretty(File::create_new(dir.join("audit.json"))?, &audit)?;
        Ok(())
    });
    save(&dir.join("launch.json"), &mut report, &status)?;
    status
}

fn verify_sample(data: &Value, report: &Value) -> Result<()> {
    records::fields(
        data,
        &json!({"profile":LONG,"mode":"live-long-no-readback","available":true,"version":2,
        "desktop":report["desktop"],"window_pid":report["window_pid"],"adapter":report["adapter"],"window_exit":0,
        "fingerprint":report["fingerprint"],"geometry_sha256":report["geometry_sha256"]}),
    )?;
    let samples = data["trace"]["samples"].as_array().context("samples")?;
    let rates = samples.iter().filter(|s| s["gpu_state"] == "rate").count();
    records::fields(
        &data["summary"],
        &json!({"available":true,"whole_process_coverage":false,"count":samples.len(),
        "over_two_intervals":0,"rate_samples":rates}),
    )?;
    ensure!(
        rates >= 2 && samples.iter().enumerate().all(|(i, s)| s["index"] == i),
        "sample continuity"
    );
    let gap_limit = records::number(data, "interval_ms")?
        .checked_mul(2_000)
        .context("v2 interval")?;
    let mut last = None;
    for s in samples {
        let begin = records::number(&s["begin"], "before_us")?;
        let end = records::number(&s["end"], "after_us")?;
        ensure!(
            begin <= end && s["memory"].is_object() && s["errors"] == json!([]),
            "invalid sample"
        );
        if let Some((prior, finish)) = last {
            ensure!(
                begin >= finish && begin > prior && begin - prior <= gap_limit,
                "sample gap"
            );
        }
        last = Some((begin, end));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exclusive_options() {
        let tag = "0123456789abcdef0123456789abcdef";
        for tail in [
            "--long capture --sample",
            "--long no-readback --sample --sample",
            "--long --long capture",
            "--long capture --script bad",
            "--long no-readback --bench",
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
        for mode in ["capture", "no-readback", "no-readback --sample"] {
            let args = format!("package sha {tag} --long {mode}")
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>();
            let o = options(&args).unwrap();
            assert!(
                o.long
                    && o.sample == mode.ends_with("--sample")
                    && o.capture == (mode == "capture")
            );
        }
        assert_eq!(native::limit(&json!(PROFILE)), 240);
        assert_eq!(native::limit(&Value::Null), 240);
        assert_eq!(native::limit(&json!(LONG)), 2520);
    }

    #[test]
    #[ignore = "requires completed EXA_LONG_RUN, EXA_LONG_PACKAGE, EXA_LONG_SHA"]
    fn long_recorded() -> Result<()> {
        let dir = PathBuf::from(env::var("EXA_LONG_RUN")?);
        let out = dir.join("out");
        let read = |name: &str| records::parse(&fs::read_to_string(dir.join(name))?);
        let p = Package::open_expected(env::var("EXA_LONG_PACKAGE")?, &env::var("EXA_LONG_SHA")?)?;
        let input = tour(&p)?;
        let bytes = serde_json::to_vec_pretty(&input)?;
        ensure!(fs::read(dir.join("route.json"))? == bytes, "wrong route");
        let report = read("launch.json")?;
        ensure!(
            matches!(
                report["mode"].as_str(),
                Some("live-long-capture" | "live-long-no-readback")
            ),
            "wrong live mode"
        );
        records::fields(
            &report,
            &json!({"profile":LONG,"timeout_seconds":native::limit(&json!(LONG)),
            "fingerprint":p.fingerprint(),"geometry_sha256":p.manifest().geometry_sha256,
            "exit":0,"window_exit":0,"timeout":false,"route_sha256":sha256(&bytes)}),
        )?;
        ensure!(
            report.get("sampling").is_some() == dir.join("resources.json").is_file(),
            "sampling presence"
        );
        let r = records::result(&out)?;
        records::fields(
            &r,
            &json!({"profile":LONG,"mode":report["mode"],"fingerprint":p.fingerprint(),
            "pid":report["window_pid"],"desktop":report["desktop"],"route_sha256":sha256(&bytes),"passed":true}),
        )?;
        if report.get("sampling").is_some() {
            let mut data = read("resources.json")?;
            verify_sample(&data, &report)?;
            let begin = data["trace"]["samples"][1]["begin"].take();
            assert!(verify_sample(&data, &report).is_err());
            data["trace"]["samples"][1]["begin"] = begin;
            data["trace"]["samples"][1]["index"] = json!(0);
            assert!(verify_sample(&data, &report).is_err());
        }
        for path in [
            "/sites/cave/eye/0",
            "/sites/reconnected/eye/2",
            "/sites/forest/fov",
            "/motion/3/yaw",
            "/steps/1/pitch",
        ] {
            let mut wrong = input.clone();
            *wrong.pointer_mut(path).unwrap() = Value::Null;
            assert!(validate_tour(&wrong).is_err());
        }
        let audit =
            live_audit::verify(&out, &r, report["mode"] == "live-long-no-readback", &input)?;
        println!("LONG_AUDIT={audit}");
        Ok(())
    }
}
