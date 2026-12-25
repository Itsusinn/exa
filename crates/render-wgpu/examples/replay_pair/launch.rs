use crate::{
    bench,
    comparison::{self, records},
    native, sampling,
};
use anyhow::{bail, ensure, Context, Result};
use exa_render_scene::Package;
use exa_render_wgpu::TerrainLayout;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    path::{Path, PathBuf},
};

#[path = "desktop.rs"]
mod desktop;
#[path = "live.rs"]
mod live;

fn path(p: &Path) -> Result<&str> {
    let s = p.to_str().context("non-Unicode path")?;
    // Godot compares the destination to its own DOS-style res:// path.
    let dos = s.strip_prefix(r"\\?\").unwrap_or(s);
    ensure!(
        dos.as_bytes().get(1) == Some(&b':') && dos.as_bytes().get(2) == Some(&b'\\'),
        "local absolute path required"
    );
    Ok(dos)
}

fn command(args: &[&str]) -> Result<String> {
    // Only filenames, switches and values, never raw command line fragments.
    // No argument can end in a separator (which could escape the closing quote).
    let mut parts = Vec::new();
    for arg in args {
        ensure!(
            !arg.is_empty() && !arg.contains(['"', '\r', '\n', '\0']) && !arg.ends_with('\\'),
            "invalid command argument"
        );
        parts.push(format!("\"{arg}\""));
    }
    Ok(parts.join(" "))
}

fn environment(user: &Path, adapter: &str, desktop: &str) -> Result<Vec<u16>> {
    let mut vars = BTreeMap::new();
    for key in [
        "SYSTEMROOT",
        "WINDIR",
        "PATH",
        "PROGRAMDATA",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "PROGRAMW6432",
        "DOTNET_ROOT",
        "DOTNET_ROOT_X64",
        "PROCESSOR_ARCHITECTURE",
        "NUMBER_OF_PROCESSORS",
    ] {
        if let Some(value) = env::var_os(key) {
            vars.insert(
                key,
                value
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("invalid {key}"))?,
            );
        }
    }
    for key in [
        "USERPROFILE",
        "HOME",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
        "DOTNET_CLI_HOME",
    ] {
        vars.insert(key, path(user)?.to_string());
    }
    for (key, name) in [
        ("EXA_SAVE_PATH", "world3d.bin"),
        ("EXA_CERT_PATH", "cert.der"),
        ("EXA_SETTINGS_PATH", "settings.cfg"),
        ("EXA_IDENTITY_PATH", "client.uuid"),
    ] {
        vars.insert(key, path(&user.join(name))?.to_string());
    }
    vars.insert("EXA_R10_DESKTOP", desktop.to_string());
    vars.insert("EXA_R10_ADAPTER", adapter.to_string());
    let mut block = Vec::new();
    for (k, v) in vars {
        block.extend(format!("{k}={v}\0").encode_utf16());
    }
    block.push(0);
    Ok(block)
}

struct Host<'a> {
    godot: bool,
    mode: &'a str,
    exe: PathBuf,
}

fn host<'a>(kind: &str, mode: &'a str, file: &str) -> Result<Host<'a>> {
    let exe = Path::new(file).canonicalize()?;
    let name = exe
        .file_name()
        .and_then(|s| s.to_str())
        .context("host filename")?
        .to_ascii_lowercase();
    ensure!(exe.is_file(), "host executable missing");
    let godot = match (kind, mode) {
        ("godot", "capture" | "no-readback")
            if name.starts_with("godot") && name.ends_with("_console.exe") =>
        {
            true
        }
        ("wgpu", "window" | "window-check" | "capture") if name == "exa-render-wgpu.exe" => false,
        _ => bail!("unsupported R10 host, executable or mode"),
    };
    Ok(Host { godot, mode, exe })
}

struct Run<'a> {
    p: &'a Package,
    input: &'a Path,
    project: &'a Path,
    root: &'a Path,
    adapter: &'a str,
    sample: bool,
    bench: bool,
    quality: bool,
    layout: TerrainLayout,
}

impl Run<'_> {
    fn start(&self, h: &Host) -> Result<(PathBuf, bool)> {
        let dir = self.root.join(h.mode);
        let user = dir.join("user");
        let out = dir.join("out");
        fs::create_dir(&dir)?;
        fs::create_dir(&user)?;
        let desktop = native::random_name()?;
        let env = environment(&user, self.adapter, &desktop)?;
        let [w, hgt] = self.p.manifest().viewport;
        let size = format!("{w}x{hgt}");
        let engine = dir.join("engine.log");
        let exe = path(&h.exe)?;
        let mut args = vec![exe];
        if h.godot {
            args.extend([
                "--path",
                path(self.project)?,
                "--windowed",
                "--resolution",
                &size,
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
                path(&engine)?,
                "--script",
                "res://tests/r10_replay.gd",
                "--",
            ]);
        }
        args.extend([path(self.input)?, self.p.fingerprint(), path(&out)?, h.mode]);
        if self.quality {
            args.push("--godot-quality");
        }
        if !h.godot && self.layout == TerrainLayout::Packed {
            args.push(TerrainLayout::FLAG);
        }
        if self.bench {
            args.push("--bench-v1");
        }
        let cmd = command(&args)?;
        fs::write(dir.join("launch.log"), format!("{desktop} {cmd}\n"))?;
        let mut report = json!({"mode":h.mode,"desktop":desktop,"command":args,"run":path(&dir)?,
            "adapter":self.adapter,"timeout_seconds":native::LIMIT,"timeout":false,"exit":null,"stdout":"stdout.log","result":"out/result.json","passed":false});
        report["host"] = json!(if h.godot { "godot" } else { "wgpu" });
        if !h.godot {
            report["terrain_layout"] = json!(self.layout);
        }
        if self.quality {
            report["profile"] = json!(records::PROFILE);
        }
        if self.bench {
            report["benchmark"] = json!(records::version(self.quality));
        }
        let mut monitor = self.sample.then(|| sampling::Monitor::new(self.adapter));
        let launched = native::run(
            exe,
            &cmd,
            &desktop,
            &env,
            &dir,
            &mut report,
            monitor.as_mut(),
        );
        let mut available = false;
        if let Some(monitor) = monitor {
            let evidence = monitor.finish(&report, self.p);
            available = evidence["available"] == true;
            serde_json::to_writer(File::create_new(dir.join("resources.json"))?, &evidence)?;
            report["sampling"] = json!({"file":"resources.json","available":available});
        }
        let status = launched.and_then(|()| {
            let r = records::result(&out)?;
            records::fields(&r["graphics"], &json!({"adapter":self.adapter}))?;
            if !h.godot && h.mode != "capture" {
                ensure!(r["window"]["desktop"] == desktop, "wrong desktop");
            }
            records::profile(&r, self.quality)?;
            records::check_layout(&r, (!h.godot).then_some(self.layout))?;
            if self.quality {
                records::fields(&r, &json!({"pid":report["window_pid"],"desktop":desktop}))?;
            }
            if self.bench {
                return bench::verify(self.p, &out, &r, &report, h.godot, self.quality);
            }
            let audit = dir.join("audit");
            fs::create_dir(&audit)?;
            comparison::verify(
                self.p,
                h.godot.then_some(out.as_path()),
                (!h.godot).then_some(out.as_path()),
                if self.quality {
                    records::quality_mode(h.mode)?
                } else {
                    h.mode
                },
                None,
                &audit,
                if h.godot {
                    TerrainLayout::Split
                } else {
                    self.layout
                },
            )
        });
        save(&dir.join("launch.json"), &mut report, &status)?;
        status?;
        Ok((out, available))
    }
}

fn save(file: &Path, report: &mut Value, status: &Result<()>) -> Result<()> {
    match status {
        Ok(()) => report["passed"] = json!(true),
        Err(e) => report["error"] = json!(format!("{e:#}")),
    }
    serde_json::to_writer_pretty(File::create_new(file)?, report)?;
    Ok(())
}

fn options(mut args: &[String]) -> Result<(bool, bool, bool, &[String])> {
    let (mut sample, mut bench, mut quality) = (false, false, false);
    while let Some(arg) = args.first().filter(|s| s.starts_with("--")) {
        match arg.as_str() {
            "--godot-quality" if !quality => quality = true,
            "--bench" if !bench => bench = true,
            "--sample" if !sample => sample = true,
            _ => bail!("unknown or repeated option {arg}"),
        }
        args = &args[1..];
    }
    Ok((sample, bench, quality, args))
}

fn modes(hosts: &[Host], sample: bool, bench: bool, quality: bool) -> Result<()> {
    ensure!(
        !quality || matches!(hosts,[h] if h.godot),
        "--godot-quality requires single Godot"
    );
    ensure!(
        !(sample || bench)
            || hosts
                .iter()
                .all(|h| matches!(h.mode, "no-readback" | "window")),
        "--bench and --sample require no-readback or window"
    );
    if let [a, b] = hosts {
        ensure!(
            a.godot != b.godot && a.mode != "capture" && b.mode != "capture",
            "pairs require Godot no-readback and one wgpu window mode"
        );
    }
    Ok(())
}

pub fn run() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    match args.first().map(String::as_str) {
        Some("--native-package") => return desktop::package::run(&args[1..]),
        Some("--native-drops") => {
            return desktop::drops::run(&args[1..], desktop::drops::Scenario::Drops)
        }
        Some("--native-rescue") => {
            return desktop::drops::run(&args[1..], desktop::drops::Scenario::Rescue)
        }
        Some("--native-quality") => return desktop::run(desktop::Mode::Quality, &args[1..]),
        Some("--native-window") => return desktop::run(desktop::Mode::Demo, &args[1..]),
        Some("--native-menu") => return desktop::run(desktop::Mode::Menu, &args[1..]),
        Some("--native-world") => return desktop::run(desktop::Mode::World, &args[1..]),
        Some("--native-aid") => return desktop::run(desktop::Mode::Aid, &args[1..]),
        Some("--native-life") => return desktop::run(desktop::Mode::Life, &args[1..]),
        Some("--native-horizon") => return desktop::run(desktop::Mode::Horizon, &args[1..]),
        Some("--native-industry") => return desktop::run(desktop::Mode::Industry, &args[1..]),
        Some("--native-utility") => return desktop::run(desktop::Mode::Utility, &args[1..]),
        Some("--native-operation") => return desktop::run(desktop::Mode::Operation, &args[1..]),
        Some("--native-station") => return desktop::run(desktop::Mode::Station, &args[1..]),
        _ => {}
    }
    if args.first().is_some_and(|arg| arg == "--live-report") {
        return live::report::run(&args[1..]);
    }
    if args.first().is_some_and(|arg| arg == "--live") {
        return live::run(&args[1..]);
    }
    let [input, sha, dest, rest @ ..] = args.as_slice() else {
        bail!("usage: replay_pair PACKAGE SHA256 NEW_DIR [--packed-terrain] [--godot-quality] [--bench] [--sample] [godot no-readback|capture GODOT_CONSOLE] [wgpu window|window-check|capture WGPU_EXE]");
    };
    let (layout, rest) = TerrainLayout::options(rest);
    let (sample, bench, quality, rest) = options(rest)?;
    ensure!(
        matches!(rest.len(), 3 | 6),
        "supply one or two host triples"
    );
    let hosts = rest
        .as_chunks::<3>()
        .0
        .iter()
        .map(|[kind, mode, file]| host(kind, mode, file))
        .collect::<Result<Vec<_>>>()?;
    modes(&hosts, sample, bench, quality)?;
    let wgpu = hosts.iter().any(|h| !h.godot);
    ensure!(
        wgpu || layout == TerrainLayout::Split,
        "--packed-terrain requires wgpu"
    );
    let adapter = env::var("EXA_R10_ADAPTER").context("set full EXA_R10_ADAPTER")?;
    ensure!(!adapter.trim().is_empty(), "missing hardware adapter");
    let project = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../godot")
        .canonicalize()?;
    if hosts.iter().any(|h| h.godot) {
        ensure!(
            project.join("tests/r10_replay.gd").is_file()
                && project.join(".godot/extension_list.cfg").is_file(),
            "import the workspace Godot project first"
        );
    }
    let input = Path::new(input).canonicalize()?;
    let p = Package::open_expected(&input, sha)?;
    let root = comparison::output(Path::new(dest), &[&input])?;
    let run = Run {
        p: &p,
        input: &input,
        project: &project,
        root: &root,
        adapter: &adapter,
        sample,
        bench,
        quality,
        layout,
    };
    let mut report = json!({"passed":false,"adapter":adapter,"fingerprint":p.fingerprint(),"geometry_sha256":p.manifest().geometry_sha256,
        "order":hosts.iter().map(|h|h.mode).collect::<Vec<_>>(),"paired":hosts.len()==2});
    if wgpu {
        report["terrain_layout"] = json!(layout);
    }
    if quality {
        report["profile"] = json!(records::PROFILE);
    }
    if bench {
        report["benchmark"] = json!(records::version(quality));
    }
    let mut available = true;
    let status = (|| {
        let (mut gd, mut wg) = (None, None);
        for h in &hosts {
            let (out, sampled) = run
                .start(h)
                .with_context(|| format!("{} unverified", h.mode))?;
            available &= sampled;
            if h.godot {
                gd = Some(out);
            } else {
                wg = Some((out, h.mode));
            }
        }
        if let (false, Some(g), Some((w, mode))) = (bench, gd, wg) {
            let dest = root.join("audit");
            fs::create_dir(&dest)?;
            comparison::verify(&p, Some(&g), Some(&w), mode, None, &dest, layout)?;
        }
        if sample {
            report["sampling_available"] = json!(available);
            ensure!(
                available,
                "resource sampling unverified, see resources.json"
            );
        }
        Ok(())
    })();
    save(&root.join("run.json"), &mut report, &status)?;
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_uncapped_window_paths_for_bench() {
        for flags in [["--sample", "--bench"], ["--bench", "--sample"]] {
            assert_eq!(
                options(&flags.map(String::from)).unwrap(),
                (true, true, false, &[][..])
            );
        }
        assert!(options(&["--bench".into(), "--bench".into()]).is_err());
        for mode in [
            "capture",
            "probe",
            "window-check",
            "offscreen",
            "no-readback",
            "window",
        ] {
            let h = Host {
                godot: mode == "no-readback",
                mode,
                exe: PathBuf::new(),
            };
            assert_eq!(
                modes(&[h], false, true, false).is_ok(),
                matches!(mode, "no-readback" | "window")
            );
        }
    }
    #[test]
    fn isolated_quality_only() {
        let gd = || Host {
            godot: true,
            mode: "no-readback",
            exe: PathBuf::new(),
        };
        let wg = || Host {
            godot: false,
            mode: "window",
            exe: PathBuf::new(),
        };
        assert!(modes(&[gd()], true, true, true).is_ok());
        assert!(modes(&[gd(), wg()], false, false, true).is_err());
        assert!(modes(&[wg()], false, false, true).is_err());
        assert!(modes(
            &[Host {
                mode: "capture",
                ..gd()
            }],
            false,
            true,
            true
        )
        .is_err());
        for second in ["--godot-quality", "--common", "--unknown"] {
            assert!(options(&["--godot-quality".into(), second.into()]).is_err());
        }
    }
    #[test]
    fn fixed_arguments_and_private_environment() {
        assert_eq!(command(&["a b", "a&b"]).unwrap(), r#""a b" "a&b""#);
        for arg in ["\"", "abc\\", "\n"] {
            assert!(command(&[arg]).is_err());
        }
        let raw = environment(Path::new(r"C:\test dir"), "device", "desk").unwrap();
        let vars = String::from_utf16(&raw).unwrap();
        assert!(vars.ends_with("\0\0") && vars.contains("EXA_CERT_PATH=C:\\test dir\\cert.der\0"));
        assert!(!vars.split('\0').any(|v| v.starts_with("CDDA_")));
    }
}
