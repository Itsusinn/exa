use crate::{native, records};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::{collections::BTreeMap, env, fs::File, path::Path};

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
    match args.first().map(String::as_str) {
        Some("--native-package") => desktop::package::run(&args[1..]),
        Some("--native-drops") => desktop::drops::run(&args[1..]),
        Some("--native-window") => desktop::run(desktop::Mode::Demo, &args[1..]),
        Some("--native-menu") => desktop::run(desktop::Mode::Menu, &args[1..]),
        Some("--native-world") => desktop::run(desktop::Mode::World, &args[1..]),
        Some("--native-horizon") => desktop::run(desktop::Mode::Horizon, &args[1..]),
        Some("--native-industry") => desktop::run(desktop::Mode::Industry, &args[1..]),
        _ => bail!("expected --native-window, --native-menu, --native-world, --native-industry, --native-drops, --native-horizon or --native-package"),
    }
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
        assert!(!vars.contains("EXA_MCP"));
    }
}
