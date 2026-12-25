use crate::{native, records, sampling};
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

fn path(p: &Path) -> Result<&str> {
    let s = p.to_str().context("non-Unicode path")?;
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
    ensure!(
        kind == "wgpu"
            && matches!(mode, "window" | "window-check" | "capture")
            && name == "exa-render-wgpu.exe",
        "unsupported replay host or mode"
    );
    Ok(Host { mode, exe })
}

struct Run<'a> {
    p: &'a Package,
    input: &'a Path,
    root: &'a Path,
    adapter: &'a str,
    sample: bool,
    bench: bool,
    layout: TerrainLayout,
}

impl Run<'_> {
    fn start(&self, h: &Host) -> Result<bool> {
        let dir = self.root.join(h.mode);
        let user = dir.join("user");
        let out = dir.join("out");
        fs::create_dir(&dir)?;
        fs::create_dir(&user)?;
        let desktop = native::random_name()?;
        let env = environment(&user, self.adapter, &desktop)?;
        let exe = path(&h.exe)?;
        let mut args = vec![exe];
        args.extend([path(self.input)?, self.p.fingerprint(), path(&out)?, h.mode]);
        if self.layout == TerrainLayout::Packed {
            args.push(TerrainLayout::FLAG);
        }
        if self.bench {
            args.push("--bench-v1");
        }
        let cmd = command(&args)?;
        fs::write(dir.join("launch.log"), format!("{desktop} {cmd}\n"))?;
        let mut report = json!({"mode":h.mode,"desktop":desktop,"command":args,"run":path(&dir)?,
            "adapter":self.adapter,"timeout_seconds":native::LIMIT,"timeout":false,"exit":null,"stdout":"stdout.log","result":"out/result.json","passed":false});
        report["host"] = json!("wgpu");
        report["terrain_layout"] = json!(self.layout);
        if self.bench {
            report["benchmark"] = json!("r10-d1b-v1");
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
            if h.mode != "capture" {
                ensure!(r["window"]["desktop"] == desktop, "wrong desktop");
            }
            let manifest = self.p.manifest();
            let batches = manifest.frames.iter().map(|f| f.batches.len()).sum::<usize>();
            let expected = batches * if self.bench { 4 } else { 1 };
            records::fields(&r, &json!({
                "passed": true, "mode": h.mode, "fingerprint": self.p.fingerprint(),
                "geometry_sha256": manifest.geometry_sha256, "terrain_layout": self.layout,
                "batches": expected, "gpu_completed": expected
            }))?;
            if self.bench {
                records::fields(&r, &json!({"pid":report["window_pid"], "benchmark": report["benchmark"], "captures":0}))
            } else {
                records::fields(&r, &json!({"steps":manifest.frames.len(),"remaining_ids":0,"remaining_objects":0}))
            }
        });
        save(&dir.join("launch.json"), &mut report, &status)?;
        status?;
        Ok(available)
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

fn options(mut args: &[String]) -> Result<(bool, bool, &[String])> {
    let (mut sample, mut bench) = (false, false);
    while let Some(arg) = args.first().filter(|s| s.starts_with("--")) {
        match arg.as_str() {
            "--bench" if !bench => bench = true,
            "--sample" if !sample => sample = true,
            _ => bail!("unknown or repeated option {arg}"),
        }
        args = &args[1..];
    }
    Ok((sample, bench, args))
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
    let [input, sha, dest, rest @ ..] = args.as_slice() else {
        bail!("usage: replay_pair PACKAGE SHA256 NEW_DIR [--packed-terrain] [--bench] [--sample] wgpu window|window-check|capture WGPU_EXE");
    };
    let (layout, rest) = TerrainLayout::options(rest);
    let (sample, bench, rest) = options(rest)?;
    let [kind, mode, file] = rest else {
        bail!("expected wgpu MODE WGPU_EXE")
    };
    let host = host(kind, mode, file)?;
    ensure!(
        !(sample || bench) || mode == "window",
        "--bench and --sample require window"
    );
    let adapter = env::var("EXA_R10_ADAPTER").context("set full EXA_R10_ADAPTER")?;
    ensure!(!adapter.trim().is_empty(), "missing hardware adapter");
    let input = Path::new(input).canonicalize()?;
    let p = Package::open_expected(&input, sha)?;
    let root = records::output(Path::new(dest), &[&input])?;
    let run = Run {
        p: &p,
        input: &input,
        root: &root,
        adapter: &adapter,
        sample,
        bench,
        layout,
    };
    let mut report = json!({"passed":false,"adapter":adapter,"fingerprint":p.fingerprint(),"geometry_sha256":p.manifest().geometry_sha256,
        "mode":mode, "terrain_layout":layout});
    let status = run.start(&host).and_then(|available| {
        if sample {
            report["sampling_available"] = json!(available);
            ensure!(
                available,
                "resource sampling unverified, see resources.json"
            );
        }
        Ok(())
    });
    save(&root.join("run.json"), &mut report, &status)?;
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sampling_and_benchmark_options_are_unique() {
        for flags in [["--sample", "--bench"], ["--bench", "--sample"]] {
            assert_eq!(
                options(&flags.map(String::from)).unwrap(),
                (true, true, &[][..])
            );
        }
        assert!(options(&["--bench".into(), "--bench".into()]).is_err());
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
