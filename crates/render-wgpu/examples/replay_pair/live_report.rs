//! Offline only. A fresh report directory, no native launch or GPU calls.
use super::*;
use crate::resources;
use records::{fields, number};
use std::{collections::HashSet, io::BufWriter, os::windows::fs::MetadataExt};

#[path = "../bench_report/identity.rs"]
mod identity;
#[path = "live_stats.rs"]
mod stats;

const MODE: &str = "live-long-no-readback";

fn hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|c| c.is_ascii_hexdigit())
}

fn local(p: &Path) -> Result<()> {
    ensure!(
        p.symlink_metadata()?.file_attributes() & 0x400 == 0,
        "redirected evidence"
    );
    Ok(())
}

#[derive(Default)]
struct Series {
    names: HashSet<String>,
    desktops: HashSet<String>,
    users: HashSet<String>,
    frames: HashSet<String>,
    windows: HashSet<(u64, u64)>,
    last_end: u64,
    last_job: u64,
    config: Option<Value>,
    luid: Option<Value>,
}

impl Series {
    fn bind(&mut self, a: &Value, r: &Value, uuid: &str, digest: &str) -> Result<()> {
        let start = number(&r["startup"], "unix_us")?;
        let desktop = a["desktop"].as_str().context("desktop")?;
        ensure!(
            desktop.strip_prefix("exa-r10-").is_some_and(|s| hex(s, 32))
                && self.desktops.insert(desktop.to_lowercase())
                && self.users.insert(uuid.to_lowercase())
                && self.frames.insert(digest.to_owned())
                && self.windows.insert((number(r, "pid")?, start))
                && start > self.last_end,
            "duplicate or out-of-order evidence"
        );
        self.last_end = number(&r["finished"], "unix_us")?;
        ensure!(self.last_end > start, "process time");
        let config = json!([a["command"][0], a["dll_sha256"], r["graphics"]]);
        ensure!(
            self.config.get_or_insert_with(|| config.clone()) == &config,
            "different graphics, engine or DLL"
        );
        Ok(())
    }

    fn sample(&mut self, data: &Value, a: &Value) -> Result<()> {
        verify_sample(data, a)?;
        fields(
            data,
            &json!({"scope":"Godot + game + in-process authority","launch_record":"launch.json"}),
        )?;
        identity::sampling(data, a, a, true)?;
        let luid = &data["trace"]["luid"];
        ensure!(
            self.luid.get_or_insert_with(|| luid.clone()) == luid
                && number(&data["trace"]["setup_begin"], "filetime_100ns")? > self.last_job,
            "different LUID or overlapping samplers"
        );
        self.last_job = number(&data["job_empty"], "filetime_100ns")?;
        Ok(())
    }
}

fn ledger(dir: &Path) -> Result<(String, u64)> {
    let before = identity::strict(&dir.join("before.json"))?;
    let after = identity::strict(&dir.join("after.json"))?;
    for v in [&before, &after] {
        fields(
            v,
            &json!({"seed":12345,"sandbox":true,"supports":[3,3],"sections_checked":2}),
        )?;
    }
    fields(
        &before,
        &json!({"elapsed_ticks":0,"identity":null,"planks":0,"targets":[7,7]}),
    )?;
    fields(&after, &json!({"planks":2,"targets":[0,0]}))?;
    let uuid = fs::read_to_string(dir.join("user/client.uuid"))?
        .trim()
        .to_owned();
    let ticks = number(&after, "elapsed_ticks")?;
    ensure!(
        ticks > 0
            && after["identity"] == uuid
            && uuid.split('-').map(str::len).eq([8, 4, 4, 4, 12])
            && hex(&uuid.replace('-', ""), 32),
        "user or save ledger"
    );
    let settings = fs::read_to_string(dir.join("user/settings.cfg"))?;
    for line in [
        "gi=true",
        "quality=\"high\"",
        "antialiasing=\"msaa4\"",
        "fov=72.0",
    ] {
        let (key, _) = line.split_once('=').unwrap();
        ensure!(
            settings
                .lines()
                .filter(|s| s.starts_with(&format!("{key}=")))
                .eq([line]),
            "settings mismatch"
        );
    }
    Ok((uuid, ticks))
}

fn launch(
    dir: &Path,
    a: &Value,
    r: &Value,
    route: &Value,
    hash: &str,
    sampled: bool,
) -> Result<()> {
    let adapter = env::var("EXA_R10_ADAPTER")?;
    let desktop = a["desktop"].as_str().context("desktop")?;
    let exe = a["command"][0].as_str().context("executable")?;
    ensure!(
        Path::new(exe).is_absolute()
            && Path::new(exe).file_name()
                == Some("Godot_v4.7.2-stable_mono_win64_console.exe".as_ref()),
        "engine"
    );
    let project = dir
        .parent()
        .and_then(Path::parent)
        .context("repo")?
        .join("godot");
    let log = dir.join("engine.log");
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
        path(dir)?,
        hash,
        MODE,
    ];
    let expected = format!("{desktop} {}\n", command(&args)?);
    ensure!(
        fs::read_to_string(dir.join("launch.log"))? == expected
            && fs::read_to_string(dir.join("exit.txt"))?.trim() == "0",
        "launch log or exit"
    );
    for v in [a, r] {
        fields(
            v,
            &json!({"profile":LONG,"mode":MODE,"passed":true,"desktop":desktop,"fingerprint":route["fingerprint"],"route_sha256":hash}),
        )?;
        ensure!(
            v.get("error").is_none() && v.get("benchmark").is_none(),
            "failure or benchmark"
        );
    }
    fields(
        a,
        &json!({"command":args,"adapter":adapter,"host":"godot","timeout_seconds":native::limit(&json!(LONG)),
        "timeout":false,"exit":0,"window_exit":0,"run":path(dir)?,"result":"out/result.json","stdout":"stdout.log",
        "geometry_sha256":route["geometry_sha256"],"window_pid":r["pid"]}),
    )?;
    let valid_pid = |v: &Value| {
        v.as_u64()
            .is_some_and(|x| (1..=u32::MAX as u64).contains(&x))
    };
    ensure!(
        valid_pid(&a["pid"])
            && valid_pid(&r["pid"])
            && a["pid"] != r["pid"]
            && hex(a["dll_sha256"].as_str().context("DLL")?, 64)
            && a["loopback_udp_ports"]
                .as_array()
                .is_some_and(|p| p.len() == 2
                    && p.iter()
                        .all(|v| v.as_u64().is_some_and(|x| (1..=65535).contains(&x)))),
        "launch identity"
    );
    ensure!(
        sampled == a.get("sampling").is_some()
            && sampled == dir.join("resources.json").try_exists()?,
        "sampling presence"
    );
    if sampled {
        ensure!(
            a["sampling"] == json!({"available":true,"file":"resources.json"}),
            "sampling status"
        );
    }
    let g = &r["graphics"];
    fields(
        g,
        &json!({"version":"4.7.2-stable (official)","display":"Windows","adapter":adapter,"viewport":[1280,800],"driver":"vulkan",
        "method":"forward_plus","audio":"Dummy","vsync":0,"max_fps":120,"msaa":2,"aa":0,"taa":false,"gi":true,
        "scale":1,"shadows":2,"quality":2,"particles":2,"fov":72}),
    )?;
    ensure!(
        !adapter.trim().is_empty() && g["api"].as_str().is_some_and(|s| !s.is_empty()),
        "adapter or API"
    );
    Ok(())
}

fn logs(dir: &Path, r: &Value, rows: &[Value]) -> Result<()> {
    let log = fs::read_to_string(dir.join("engine.log"))?.replace("\r\n", "\n");
    let stdout = fs::read_to_string(dir.join("stdout.log"))?.replace("\r\n", "\n");
    let g = &r["graphics"];
    let device = log.lines().nth(1).context("missing device")?;
    let prefix = format!(
        "Vulkan {} - Forward+ - Using Device #",
        g["api"].as_str().context("api")?
    );
    let suffix = format!(" - {}", g["adapter"].as_str().context("adapter")?);
    let (index, vendor) = device
        .strip_prefix(&prefix)
        .and_then(|v| v.strip_suffix(&suffix))
        .and_then(|v| v.split_once(": "))
        .context("device log")?;
    ensure!(
        index.parse::<u32>().is_ok() && !vendor.is_empty(),
        "device description"
    );
    let mut expected=format!("Godot Engine v4.7.2.stable.mono.official.ed1daf0bf - https://godotengine.org\n{device}\n\n");
    for e in r["events"].as_array().context("events")? {
        let frame = number(e, "frame")? as usize;
        let phase = if frame == 0 {
            "boot"
        } else {
            let row = &rows[frame - 1];
            ensure!(e["generation"] == row["generation"], "event generation");
            row["phase"].as_str().context("phase")?
        };
        let label = e["label"].as_str().context("label")?;
        // A single proof pass can emit guard, coverage and full on one frame.
        let phase = if label.ends_with("_coverage") || label.ends_with("_full") {
            label
        } else {
            phase
        };
        expected += &format!("LIVE {label} {frame} {phase}\n");
    }
    expected += "R10_LIVE PASS\n";
    ensure!(log==expected && stdout==format!("Initialize godot-rust (API v4.7.stable.official, runtime v4.7.2.stable.mono.official, safeguards strict)\n{expected}"),"engine or stdout timeline");
    Ok(())
}

fn audit_match(saved: &[u8], current: &Value) -> Result<bool> {
    if saved == serde_json::to_vec_pretty(current)? {
        return Ok(false);
    }
    let mut old = current.clone();
    for site in ["forest", "landing", "mountain", "cave", "castle", "gallery"] {
        old["tour"][site]
            .as_object_mut()
            .context("site")?
            .remove("fill_frames");
    }
    ensure!(saved == serde_json::to_vec_pretty(&old)?, "audit differs");
    Ok(true)
}

fn single(
    series: &mut Series,
    root: &Path,
    dest: &Path,
    spec: &str,
    route: &Value,
    bytes: &[u8],
) -> Result<Value> {
    let (name, id) = spec.split_once('=').context("expected N#=ID or S#=ID")?;
    let sampled = name.starts_with('S');
    ensure!(
        (sampled || name.starts_with('N'))
            && name[1..]
                .parse::<u32>()
                .is_ok_and(|n| n.to_string() == name[1..])
            && hex(id, 32)
            && series.names.insert(name.to_owned()),
        "invalid or duplicate run"
    );
    let dir = root.join(format!("r10-live-{id}"));
    let out = dir.join("out");
    for d in [&dir, &out, &dir.join("user")] {
        local(d)?;
    }
    let mut digests = BTreeMap::new();
    for file in [
        "launch.json",
        "launch.log",
        "exit.txt",
        "engine.log",
        "stdout.log",
        "before.json",
        "after.json",
        "route.json",
        "audit.json",
        "out/frames.jsonl",
        "out/cuts.jsonl",
        "out/result.json",
        "user/settings.cfg",
        "user/world3d.bin",
        "user/client.uuid",
        "resources.json",
    ] {
        if !sampled && file == "resources.json" {
            continue;
        }
        let p = dir.join(file);
        local(&p)?;
        if file == "user/world3d.bin" {
            let mut magic = [0u8; 8];
            std::io::Read::read_exact(&mut File::open(p)?, &mut magic)?;
            ensure!(&magic == b"DNG3D001", "save header");
            continue;
        }
        let data = fs::read(&p)?;
        ensure!(
            !data.is_empty() && (!file.ends_with(".jsonl") || data.ends_with(b"\n")),
            "empty or truncated {file}"
        );
        if file == "route.json" {
            ensure!(data == bytes, "route mismatch");
        }
        if !file.starts_with("user/") && file != "after.json" {
            digests.insert(file, sha256(&data));
        }
    }
    let a = identity::strict(&dir.join("launch.json"))?;
    let r = identity::strict(&out.join("result.json"))?;
    launch(&dir, &a, &r, route, &sha256(bytes), sampled)?;
    let (uuid, ticks) = ledger(&dir)?;
    series.bind(&a, &r, &uuid, &digests["out/frames.jsonl"])?;
    let (audit, rows) = live_audit::verified_rows(&out, &r, true, route)?;
    logs(&dir, &r, &rows)?;
    let legacy = audit_match(&fs::read(dir.join("audit.json"))?, &audit)?;
    let mut report = stats::analyze(&r, &rows, route)?;
    drop(rows);
    let mut data = Value::Null;
    if sampled {
        let raw = identity::strict(&dir.join("resources.json"))?;
        series.sample(&raw, &a)?;
        data = resources::report_with(&raw, |begin, end| stats::timeline(&r, &report, begin, end))?;
        let mut details = BufWriter::new(File::create_new(dest.join(format!("{name}.jsonl")))?);
        for row in data["details"].as_array().context("details")? {
            serde_json::to_writer(&mut details, row)?;
            writeln!(details)?;
        }
        details.flush()?;
        data.as_object_mut().unwrap().remove("details");
    }
    report["resources"] = data;
    report["evidence"] = json!({"name":name,"id":id,"pid":r["pid"],"launcher_pid":a["pid"],"sampled":sampled,"sha256":digests,
        "dll_sha256":a["dll_sha256"],"legacy_audit":legacy,"graphics":r["graphics"],"elapsed_ticks":ticks});
    report["audit"] = audit;
    Ok(report)
}

pub(in crate::launch) fn run(args: &[String]) -> Result<()> {
    let [input, sha, tag, runs @ ..] = args else {
        bail!("--live-report PACKAGE SHA NEW_32_HEX_ID [N#=ID|S#=ID]...")
    };
    ensure!(
        hex(tag, 32) && !runs.is_empty(),
        "new report ID and records required"
    );
    let p = Package::open_expected(input, sha)?;
    let route = tour(&p)?;
    let bytes = serde_json::to_vec_pretty(&route)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    local(&root)?;
    let dest = root.join(format!("r10-live-report-{tag}"));
    fs::create_dir(&dest)?;
    let mut series = Series::default();
    let mut reports = Vec::new();
    for spec in runs {
        eprintln!("checking {spec}");
        reports.push(
            single(&mut series, &root, &dest, spec, &route, &bytes)
                .with_context(|| spec.clone())?,
        );
    }
    let report = json!({"version":"r10-long-report-v1","fingerprint":sha,"geometry_sha256":route["geometry_sha256"],"route_sha256":sha256(&bytes),"runs":reports});
    let mut file = BufWriter::new(File::create_new(dest.join("report.json"))?);
    serde_json::to_writer(&mut file, &report)?;
    file.flush()?;
    println!("{}", dest.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_audit_is_all_or_nothing() -> Result<()> {
        let mut current = json!({"tour":{}});
        for site in ["forest", "landing", "mountain", "cave", "castle", "gallery"] {
            current["tour"][site] = json!({"hold_frames":45});
        }
        let old = serde_json::to_vec_pretty(&current)?;
        for (_, v) in current["tour"].as_object_mut().unwrap() {
            v["fill_frames"] = json!(36);
        }
        assert!(audit_match(&old, &current)?);
        assert!(!audit_match(
            &serde_json::to_vec_pretty(&current)?,
            &current
        )?);
        let mut wrong = current.clone();
        wrong["tour"]["cave"]
            .as_object_mut()
            .unwrap()
            .remove("fill_frames");
        assert!(audit_match(&serde_json::to_vec_pretty(&wrong)?, &current).is_err());
        current["tour"]["cave"]["hold_frames"] = json!(44);
        assert!(audit_match(&old, &current).is_err());
        Ok(())
    }

    #[test]
    fn duplicate_is_not_another_process() -> Result<()> {
        for fault in ["desktop", "user", "frames", "order", "config"] {
            let mut group = Series::default();
            let mut a = json!({"desktop":format!("exa-r10-{:032x}",1),"dll_sha256":"dll","command":["engine"]});
            let mut r = json!({"pid":1,"startup":{"unix_us":10},"finished":{"unix_us":20}});
            group.bind(&a, &r, "user", "frames")?;
            if fault != "desktop" {
                a["desktop"] = json!(format!("exa-r10-{:032x}", 2));
            }
            if fault == "config" {
                a["dll_sha256"] = json!("diff");
            }
            if fault != "order" {
                r["startup"]["unix_us"] = json!(30);
            }
            r["finished"]["unix_us"] = json!(40);
            assert!(group
                .bind(
                    &a,
                    &r,
                    if fault == "user" { "user" } else { "other" },
                    if fault == "frames" {
                        "frames"
                    } else {
                        "different"
                    }
                )
                .is_err());
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a sampled EXA_LONG_RUN and EXA_R10_ADAPTER"]
    fn long_identity_rejections() -> Result<()> {
        let dir = PathBuf::from(env::var("EXA_LONG_RUN")?);
        let a = identity::strict(&dir.join("launch.json"))?;
        let r = identity::strict(&dir.join("out/result.json"))?;
        let route = identity::strict(&dir.join("route.json"))?;
        let hash = sha256(&fs::read(dir.join("route.json"))?);
        let check = |a: &Value, r: &Value, s| launch(&dir, a, r, &route, &hash, s);
        check(&a, &r, true)?;
        assert!(check(&a, &r, false).is_err());
        for ptr in [
            "/command/5",
            "/desktop",
            "/fingerprint",
            "/geometry_sha256",
            "/window_pid",
            "/passed",
            "/mode",
            "/run",
            "/window_exit",
            "/route_sha256",
            "/sampling/available",
        ] {
            let mut wrong = a.clone();
            *wrong.pointer_mut(ptr).unwrap() = Value::Null;
            assert!(check(&wrong, &r, true).is_err(), "{ptr}");
        }
        for ptr in [
            "/graphics/gi",
            "/graphics/adapter",
            "/graphics/max_fps",
            "/pid",
            "/profile",
            "/desktop",
        ] {
            let mut wrong = r.clone();
            *wrong.pointer_mut(ptr).unwrap() = Value::Null;
            assert!(check(&a, &wrong, true).is_err(), "{ptr}");
        }
        let mut raw = identity::strict(&dir.join("resources.json"))?;
        Series::default().sample(&raw, &a)?;
        for ptr in [
            "/image",
            "/scope",
            "/launcher_pid",
            "/window_process/pid",
            "/early_process/created_filetime_100ns",
            "/trace/samples/1/index",
        ] {
            let field = raw.pointer_mut(ptr).unwrap().take();
            assert!(Series::default().sample(&raw, &a).is_err(), "{ptr}");
            *raw.pointer_mut(ptr).unwrap() = field;
        }
        Ok(())
    }
}
