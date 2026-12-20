use crate::comparison::records::{self, fields, number, parse};
use anyhow::{ensure, Context, Result};
use exa_render_scene::{sha256, Package};
use serde_json::{json, Value};
use std::{collections::HashSet, fs, path::Path};

pub fn read(path: &Path) -> Result<Value> {
    parse(&fs::read_to_string(path)?).with_context(|| path.display().to_string())
}

// The shared duplicate-key check normalizes integral floats for graphics.
// Preserve integer vs float everywhere else, especially FILETIME and PDH.
fn strict(path: &Path) -> Result<Value> {
    let text = fs::read_to_string(path)?;
    let normalized = parse(&text).with_context(|| path.display().to_string())?;
    let mut raw: Value = serde_json::from_str(&text)?;
    if path.ends_with("result.json") && raw.get("graphics").is_some() {
        raw["graphics"] = normalized["graphics"].clone();
    }
    Ok(raw)
}

fn dos(path: &Path) -> Result<String> {
    let path = path.canonicalize()?;
    let s = path.to_str().context("non-Unicode path")?;
    Ok(s.strip_prefix(r"\\?\").unwrap_or(s).to_owned())
}

#[derive(Default)]
pub struct Seen {
    desktops: HashSet<String>,
    processes: HashSet<(u64, u64)>,
    logs: HashSet<String>,
    last_cleaned: Option<u64>,
    last_sampler: Option<(String, u64)>,
}
impl Seen {
    // Single-host inputs are supplied in acquisition order. Do not add this
    // ordering requirement to historical paired reports.
    pub fn quality_run(&mut self, h: &Host, base: &Host) -> Result<()> {
        ensure!(
            h.identity["executable"] == base.identity["executable"]
                && h.launch["desktop"] != base.launch["desktop"],
            "quality host identity"
        );
        let start = number(&h.result["startup"], "unix_us")?;
        let end = number(&h.result["cleaned"], "unix_us")?;
        ensure!(
            self.last_cleaned.is_none_or(|last| last <= start) && start < end,
            "overlapping or unordered quality runs"
        );
        self.last_cleaned = Some(end);
        if let Some(s) = &h.resources {
            let luid = s["trace"]["luid"].as_str().context("sample adapter")?;
            let setup = number(&s["trace"]["setup_begin"], "filetime_100ns")?;
            if let Some((prior, empty)) = &self.last_sampler {
                ensure!(
                    prior == luid && *empty <= setup,
                    "adapter change or overlapping samples"
                );
            }
            self.last_sampler = Some((luid.to_owned(), number(&s["job_empty"], "filetime_100ns")?));
        }
        Ok(())
    }

    pub fn record(&mut self, desktop: &str, r: &Value, log: &str) -> Result<String> {
        let hash = sha256(log.as_bytes());
        ensure!(
            self.desktops.insert(desktop.into())
                && self
                    .processes
                    .insert((number(r, "pid")?, number(&r["startup"], "unix_us")?))
                && self.logs.insert(hash.clone()),
            "duplicate benchmark evidence"
        );
        Ok(hash)
    }
}

fn check_run(
    run: &Value,
    fingerprint: &str,
    geometry: &str,
    benchmark: bool,
    quality: bool,
) -> Result<()> {
    fields(
        run,
        &json!({"paired":!quality,"passed":true,"fingerprint":fingerprint,"geometry_sha256":geometry}),
    )?;
    ensure!(
        if quality {
            run["order"] == json!(["no-readback"])
        } else {
            run["order"] == json!(["window", "no-readback"])
                || run["order"] == json!(["no-readback", "window"])
        },
        "unexpected host order"
    );
    ensure!(
        run["adapter"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty()),
        "missing adapter"
    );
    version(run, benchmark, quality)
}

fn version(row: &Value, benchmark: bool, quality: bool) -> Result<()> {
    records::profile(row, quality)?;
    if benchmark {
        ensure!(
            row["benchmark"] == records::version(quality),
            "unexpected benchmark version"
        );
    } else {
        ensure!(row.get("benchmark").is_none(), "benchmark used as baseline");
    }
    Ok(())
}

fn command(
    a: &Value,
    log: &str,
    dir: &Path,
    input: &Path,
    godot: bool,
    benchmark: bool,
    p: &Package,
) -> Result<()> {
    let [w, h] = p.manifest().viewport;
    let desktop = a["desktop"].as_str().context("desktop")?;
    ensure!(
        desktop
            .strip_prefix("exa-r10-")
            .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())),
        "desktop identity"
    );
    let args: Vec<String> = serde_json::from_value(a["command"].clone())?;
    let exe = args.first().context("executable")?;
    let name = exe.rsplit('\\').next().unwrap().to_ascii_lowercase();
    ensure!(
        exe.as_bytes().get(1..3) == Some(b":\\")
            && if godot {
                name.starts_with("godot") && name.ends_with("_console.exe")
            } else {
                name == "exa-render-wgpu.exe"
            },
        "unexpected executable"
    );
    let mut expected = vec![exe.clone()];
    if godot {
        let project = dos(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../godot"))?;
        expected.extend(
            [
                "--path",
                &project,
                "--windowed",
                "--resolution",
                &format!("{w}x{h}"),
                "--rendering-method",
                "forward_plus",
                "--rendering-driver",
                "vulkan",
                "--disable-vsync",
                "--max-fps",
                "0",
                "--audio-driver",
                "Dummy",
                "--log-file",
                &dos(&dir.join("engine.log"))?,
                "--script",
                "res://tests/r10_replay.gd",
                "--",
            ]
            .map(String::from),
        );
    }
    expected.extend([
        dos(input)?,
        p.fingerprint().to_owned(),
        dos(&dir.join("out"))?,
        if godot { "no-readback" } else { "window" }.into(),
    ]);
    if a.get("profile").is_some() {
        expected.push("--godot-quality".into());
    }
    if benchmark {
        expected.push("--bench-v1".into());
    }
    ensure!(
        args == expected
            && !exe.contains(['"', '\r', '\n'])
            && log == format!("{desktop} \"{}\"\n", args.join("\" \"")),
        "launch arguments/log mismatch"
    );
    Ok(())
}

fn sampling(s: &Value, a: &Value, run: &Value, godot: bool) -> Result<Value> {
    version(
        s,
        run.get("benchmark").is_some(),
        run.get("profile").is_some(),
    )?;
    fields(
        s,
        &json!({"version":2,"available":true,"mode":a["mode"],"desktop":a["desktop"],
        "adapter":a["adapter"],"launch_record":"launch.json","launcher_pid":a["pid"],
        "window_pid":a["window_pid"],"window_exit":0,"fingerprint":run["fingerprint"],
        "geometry_sha256":run["geometry_sha256"]}),
    )?;
    let exe = a["command"][0]
        .as_str()
        .context("exe")?
        .to_ascii_lowercase();
    let image = s["image"]
        .as_str()
        .context("image")?
        .trim_start_matches(r"\\?\")
        .to_ascii_lowercase();
    ensure!(
        image
            == if godot {
                format!(
                    "{}.exe",
                    exe.strip_suffix("_console.exe").context("console")?
                )
            } else {
                exe
            },
        "sample image"
    );
    let created = number(&s["window_process"], "created_filetime_100ns")?;
    ensure!(
        created > 0
            && s["window_process"]["pid"] == a["window_pid"]
            && s["early_process"] == s["window_process"],
        "early/window identity"
    );
    let trace = &s["trace"];
    let times = &trace["final_times"];
    ensure!(
        number(times, "created_filetime_100ns")? == created
            && number(times, "exited_filetime_100ns")? > created,
        "final process times"
    );
    let samples = trace["samples"].as_array().context("samples")?;
    ensure!(!samples.is_empty(), "empty samples");
    for (i, sample) in samples.iter().enumerate() {
        ensure!(
            number(sample, "index")? == i as u64
                && number(&sample["times"], "created_filetime_100ns")? == created,
            "sample identity"
        );
    }
    fields(
        &s["summary"],
        &json!({"available":true,"count":samples.len()}),
    )?;
    Ok(
        json!({"version":2,"samples":samples.len(),"window_process":s["window_process"],"aligned":false}),
    )
}

pub struct Host {
    pub godot: bool,
    pub launch: Value,
    pub result: Value,
    pub identity: Value,
    pub resources: Option<Value>,
}

pub fn hosts(
    p: &Package,
    input: &Path,
    root: &Path,
    benchmark: bool,
    quality: bool,
) -> Result<Vec<Host>> {
    let run = strict(&root.join("run.json"))?;
    check_run(
        &run,
        p.fingerprint(),
        &p.manifest().geometry_sha256,
        benchmark,
        quality,
    )?;
    if quality {
        for other in ["window", "window-check", "capture", "probe"] {
            ensure!(!root.join(other).try_exists()?, "mixed host directory");
        }
    }
    let sampled = run.get("sampling_available").is_some();
    ensure!(
        !sampled || run["sampling_available"] == true,
        "sampling unavailable"
    );
    let mut hosts = Vec::new();
    for item in run["order"].as_array().context("order")? {
        let mode = item.as_str().context("mode")?;
        let godot = mode == "no-readback";
        let host = if godot { "godot" } else { "wgpu" };
        let dir = root.join(mode);
        let a = strict(&dir.join("launch.json"))?;
        let r = strict(&dir.join("out/result.json"))?;
        version(&a, benchmark, quality)?;
        version(&r, benchmark, quality)?;
        // C2b predates launch.host. Its command and result still identify the host.
        if benchmark || quality || a.get("host").is_some() {
            ensure!(a["host"] == host, "launch host");
        }
        fields(
            &a,
            &json!({"run":dos(&dir)?,"mode":mode,"adapter":run["adapter"],"passed":true,
            "stdout":"stdout.log","result":"out/result.json","timeout_seconds":240}),
        )?;
        ensure!(
            r["graphics"]["adapter"] == run["adapter"] && (a["pid"] != a["window_pid"]) == godot,
            "adapter or PID"
        );
        for key in ["pid", "window_pid"] {
            ensure!(
                (1..=u32::MAX as u64).contains(&number(&a, key)?),
                "invalid PID"
            );
        }
        command(
            &a,
            &fs::read_to_string(dir.join("launch.log"))?,
            &dir,
            input,
            godot,
            benchmark,
            p,
        )?;
        let path = dir.join("resources.json");
        ensure!(
            path.try_exists()? == sampled && a.get("sampling").is_some() == sampled,
            "sampling mismatch"
        );
        let resources = sampled.then(|| strict(&path)).transpose()?;
        let sample = if let Some(s) = &resources {
            fields(
                &a["sampling"],
                &json!({"file":"resources.json","available":true}),
            )?;
            let mut id = sampling(s, &a, &run, godot)?;
            id["aligned"] = json!(benchmark);
            id
        } else {
            Value::Null
        };
        let mut identity = json!({"host":host,"mode":mode,"desktop":a["desktop"],"pid":a["window_pid"],
            "launcher_pid":a["pid"],"sampling":sample,"executable":a["command"][0]});
        if quality {
            identity["profile"] = json!(records::PROFILE);
            identity["material_uploads"] = r["material_uploads"].clone();
        }
        hosts.push(Host {
            resources,
            godot,
            launch: a,
            result: r,
            identity,
        });
    }
    if quality {
        return Ok(hosts);
    }
    ensure!(
        hosts[0].launch["desktop"] != hosts[1].launch["desktop"],
        "desktop reused"
    );
    ensure!(
        hosts[0].launch.get("host").is_some() == hosts[1].launch.get("host").is_some(),
        "mixed launch schemas"
    );
    if benchmark {
        // The launcher runs serially, on the same named adapter.
        if let (Some(a), Some(b)) = (&hosts[0].resources, &hosts[1].resources) {
            ensure!(
                a["trace"]["luid"] == b["trace"]["luid"]
                    && number(&a["job_empty"], "filetime_100ns")?
                        <= number(&b["trace"]["setup_begin"], "filetime_100ns")?,
                "inconsistent adapter or overlapping sampler lifetimes"
            );
        }
        ensure!(
            number(&hosts[0].result["cleaned"], "unix_us")?
                <= number(&hosts[1].result["startup"], "unix_us")?,
            "run order contradicts host UTC anchors"
        );
    }
    Ok(hosts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench;

    #[test]
    fn quality_is_single_no_readback_and_versioned() {
        let r = json!({"paired":false,"passed":true,"fingerprint":"sha","geometry_sha256":"geo",
            "adapter":"gpu","profile":records::PROFILE,"benchmark":records::version(true),"order":["no-readback"]});
        check_run(&r, "sha", "geo", true, true).unwrap();
        assert!(check_run(&r, "sha", "geo", true, false).is_err());
        assert!(check_run(&r, "sha", "geo", false, true).is_err());
        for (key, v) in [
            ("profile", Value::Null),
            ("benchmark", json!(bench::VERSION)),
            ("paired", json!(true)),
            ("order", json!(["capture"])),
            ("order", json!(["window", "no-readback"])),
        ] {
            let mut bad = r.clone();
            bad[key] = v;
            assert!(check_run(&bad, "sha", "geo", true, true).is_err());
        }
        let mut plain = r;
        plain.as_object_mut().unwrap().remove("benchmark");
        check_run(&plain, "sha", "geo", false, true).unwrap();
        assert!(check_run(&plain, "sha", "geo", true, true).is_err());
    }

    #[test]
    fn quality_runs_are_serial_and_use_one_adapter() {
        let make = |desktop: &str, t: u64, luid: &str| Host {
            godot: true,
            launch: json!({"desktop":desktop}),
            identity: json!({"executable":"godot"}),
            result: json!({"startup":{"unix_us":t},"cleaned":{"unix_us":t+1}}),
            resources: Some(
                json!({"job_empty":{"filetime_100ns":t+2},"trace":{"luid":luid,"setup_begin":{"filetime_100ns":t}}}),
            ),
        };
        let base = make("base", 1, "a");
        for other in [
            make("base", 20, "a"),
            make("new", 9, "a"),
            make("new", 11, "a"),
            make("new", 20, "b"),
        ] {
            let mut seen = Seen::default();
            seen.quality_run(&make("first", 10, "a"), &base).unwrap();
            assert!(seen.quality_run(&other, &base).is_err());
        }
    }
    #[test]
    fn samples_belong_to_actual_window_process() {
        let run = json!({"fingerprint":"sha","geometry_sha256":"geo","benchmark":bench::VERSION});
        let a = json!({"mode":"window","desktop":"desk","adapter":"device","pid":3,"window_pid":3,"command":["app"]});
        let process = json!({"created_filetime_100ns":15,"pid":3});
        let s = json!({"version":2,"benchmark":bench::VERSION,"available":true,"mode":"window","desktop":"desk",
            "adapter":"device","launch_record":"launch.json","launcher_pid":3,"window_pid":3,"window_exit":0,
            "fingerprint":"sha","geometry_sha256":"geo","early_process":process,"window_process":process,"image":"app",
            "trace":{"final_times":{"created_filetime_100ns":15,"exited_filetime_100ns":40},
            "samples":[{"index":0,"times":{"created_filetime_100ns":15}}]},"summary":{"count":1,"available":true}});
        sampling(&s, &a, &run, false).unwrap();
        for path in [
            "/version",
            "/early_process/pid",
            "/window_pid",
            "/trace/samples/0/times/created_filetime_100ns",
            "/trace/final_times/created_filetime_100ns",
        ] {
            let mut bad = s.clone();
            *bad.pointer_mut(path).unwrap() = json!(1);
            assert!(sampling(&bad, &a, &run, false).is_err());
        }
    }
    #[test]
    fn distinct_paired_evidence() {
        let r = json!({"paired":true,"passed":true,"fingerprint":"sha","geometry_sha256":"geo","adapter":"gpu","benchmark":bench::VERSION,"order":["window","no-readback"]});
        check_run(&r, "sha", "geo", true, false).unwrap();
        assert!(check_run(&r, "wrong", "geo", true, false).is_err());
        for (key, v) in [
            ("order", json!(["window"])),
            ("paired", json!(false)),
            ("benchmark", json!("old")),
        ] {
            let mut bad = r.clone();
            bad[key] = v;
            assert!(check_run(&bad, "sha", "geo", true, false).is_err());
        }
        let mut seen = Seen::default();
        let process = |pid| json!({"pid":pid,"startup":{"unix_us":20}});
        seen.record("d", &process(1), "log").unwrap();
        assert!(seen.record("d2", &process(2), "log").is_err());
        assert!(seen.record("d3", &process(1), "other").is_err());
    }
}
