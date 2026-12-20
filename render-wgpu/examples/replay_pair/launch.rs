use crate::{
    comparison::{self, records},
    native, sampling,
};
use anyhow::{bail, ensure, Context, Result};
use exa_render_scene::Package;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    path::{Path, PathBuf},
};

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
        ("wgpu", "window" | "window-check") if name == "exa-render-wgpu.exe" => false,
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
        let cmd = command(&args)?;
        fs::write(dir.join("launch.log"), format!("{desktop} {cmd}\n"))?;
        let mut report = json!({"mode":h.mode,"desktop":desktop,"command":args,"run":path(&dir)?,
            "adapter":self.adapter,"timeout_seconds":native::LIMIT,"timeout":false,"exit":null,"stdout":"stdout.log","result":"out/result.json","passed":false});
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
            if !h.godot {
                ensure!(r["window"]["desktop"] == desktop, "wrong desktop");
            }
            let audit = dir.join("audit");
            fs::create_dir(&audit)?;
            comparison::verify(
                self.p,
                h.godot.then_some(out.as_path()),
                (!h.godot).then_some(out.as_path()),
                h.mode,
                None,
                &audit,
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

pub fn run() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let [input, sha, dest, rest @ ..] = args.as_slice() else {
        bail!("usage: replay_pair PACKAGE SHA256 NEW_DIR [--sample] [godot no-readback|capture GODOT_CONSOLE] [wgpu window|window-check WGPU_EXE]");
    };
    let sample = rest.first().is_some_and(|s| s == "--sample");
    let rest = &rest[usize::from(sample)..];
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
    ensure!(
        !sample
            || hosts
                .iter()
                .all(|h| matches!(h.mode, "no-readback" | "window")),
        "--sample requires no-readback or window"
    );
    if let [a, b] = &hosts[..] {
        ensure!(
            a.godot != b.godot && a.mode != "capture" && b.mode != "capture",
            "pairs require Godot no-readback and one wgpu window mode"
        );
    }
    let adapter = env::var("EXA_R10_ADAPTER").context("set full EXA_R10_ADAPTER")?;
    ensure!(!adapter.trim().is_empty(), "missing hardware adapter");
    let project = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../godot")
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
    };
    let mut report = json!({"passed":false,"adapter":adapter,"fingerprint":p.fingerprint(),"geometry_sha256":p.manifest().geometry_sha256,
        "order":hosts.iter().map(|h|h.mode).collect::<Vec<_>>(),"paired":hosts.len()==2});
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
        if let (Some(g), Some((w, mode))) = (gd, wg) {
            let dest = root.join("audit");
            fs::create_dir(&dest)?;
            comparison::verify(&p, Some(&g), Some(&w), mode, None, &dest)?;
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
