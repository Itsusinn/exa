//! Interactive MCP sessions share a single directory for all local data.
use super::{state, transport::Outcome, Bridge};
use crate::controls::{Controls, SystemPointer};
use exa_client_runtime::{
    settings::{Mode as LaunchMode, Startup},
    Destination, GameMode,
};
use serde_json::Value;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

pub(super) fn root() -> anyhow::Result<PathBuf> {
    let dir = env::var_os("EXA_MCP_ROOT")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("EXA_MCP_ROOT is required"))?;
    let base = env::current_dir()?.join("target");
    anyhow::ensure!(
        !base.symlink_metadata()?.is_symlink(),
        "redirected target directory"
    );
    let target = base.canonicalize()?;
    let dir = std::path::absolute(dir)?;
    let relative = dir
        .strip_prefix(&base)
        .or_else(|_| dir.strip_prefix(&target))?;
    let root = confined_path(&target, relative).map_err(anyhow::Error::msg)?;
    fs::create_dir_all(&root)?;
    Ok(root)
}

impl Bridge {
    pub fn isolate(&self, mut start: Startup) -> anyhow::Result<Startup> {
        anyhow::ensure!(
            start.launch.capture.is_none() && start.launch.mode != LaunchMode::Multiplayer,
            "use exa_screenshot and exa_connect in an MCP session"
        );
        let file = |name: &str| confined_path(&self.root, name).map_err(anyhow::Error::msg);
        start.paths.settings = file("settings.json")?;
        start.paths.column_design = file("column-design.json")?;
        start.paths.save_override = Some(file("world3d.bin")?);
        start.launch.certificate = file("server.der")?;
        file("client.uuid")?;
        Ok(start)
    }
}

pub(super) fn confined_path(root: &Path, value: impl AsRef<Path>) -> Result<PathBuf, String> {
    use std::path::Component;
    let path = value.as_ref();
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err("expected a relative path within EXA_MCP_ROOT".into());
    }
    let mut cursor = root.to_path_buf();
    for part in path.components() {
        cursor.push(part);
        match cursor.symlink_metadata() {
            Ok(m) if m.is_symlink() => return Err("symlinks are not allowed in MCP paths".into()),
            Ok(_) => {
                let actual = cursor.canonicalize().map_err(|e| e.to_string())?;
                if !actual.starts_with(root) {
                    return Err("path escapes EXA_MCP_ROOT".into());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(cursor)
}

pub(super) fn world(
    args: &Value,
    controls: &mut Controls,
    pointer: &SystemPointer<'_>,
    root: &Path,
) -> Outcome {
    match args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default()
    {
        "close" => {
            let effects = controls.game.disconnect();
            controls.apply(effects, pointer);
            controls.sync_ui(pointer);
        }
        "open" => {
            let mode = args
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("sandbox");
            let destination = match mode {
                "demo" => Destination::Demo,
                "sandbox" | "survival" => {
                    let save = confined_path(
                        root,
                        args.get("save")
                            .and_then(Value::as_str)
                            .unwrap_or_else(|| default_save_name(mode)),
                    )?;
                    if let Some(parent) = save.parent() {
                        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    Destination::Singleplayer {
                        save,
                        name: args
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("MCP Tester")
                            .to_owned(),
                        mode: if mode == "survival" {
                            GameMode::Survival
                        } else {
                            GameMode::Sandbox
                        },
                    }
                }
                other => return Err(format!("unknown world mode {other}")),
            };
            let effects = controls.game.enter_destination(destination);
            controls.apply(effects, pointer);
            controls.sync_ui(pointer);
        }
        other => return Err(format!("unknown world action {other}")),
    }
    Ok(state(controls))
}

fn default_save_name(mode: &str) -> &'static str {
    if mode == "survival" {
        "survival.bin"
    } else {
        "sandbox.bin"
    }
}

// The editable multiplayer form must honor the same boundary as exa_connect.
pub(crate) fn check_menu(start: &Startup, root: &Path) -> Result<(), String> {
    if start.launch.mode == LaunchMode::Multiplayer {
        let cert = start
            .launch
            .certificate
            .strip_prefix(root)
            .map_err(|_| "expected a certificate inside the MCP directory")?;
        endpoint(&start.launch.server, root, cert)?;
    }
    Ok(())
}

fn endpoint(
    address: &str,
    root: &Path,
    certificate: &Path,
) -> Result<(std::net::SocketAddr, PathBuf), String> {
    let address = address
        .parse::<std::net::SocketAddr>()
        .ok()
        .filter(|a| a.ip().is_loopback() && a.port() != 0)
        .ok_or("a loopback address and port are required")?;
    let cert = confined_path(root, certificate)?;
    if !cert.is_file() {
        return Err("server certificate not found".into());
    }
    Ok((address, cert))
}

pub(super) fn connect(
    args: &Value,
    controls: &mut Controls,
    pointer: &SystemPointer<'_>,
    root: &Path,
) -> Outcome {
    let (address, cert) = endpoint(
        args["address"].as_str().ok_or("address is required")?,
        root,
        Path::new(
            args["certificate"]
                .as_str()
                .ok_or("certificate is required")?,
        ),
    )?;
    let effects = controls.game.enter_destination(Destination::Multiplayer {
        address: address.to_string(),
        certificate: cert.to_str().ok_or("invalid certificate path")?.to_owned(),
        name: args
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("MCP Tester")
            .to_owned(),
    });
    controls.apply(effects, pointer);
    controls.sync_ui(pointer);
    Ok(state(controls))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn world_modes_have_isolated_default_saves() {
        assert_eq!(default_save_name("sandbox"), "sandbox.bin");
        assert_eq!(default_save_name("survival"), "survival.bin");
        assert_eq!(default_save_name("other"), "sandbox.bin");
    }
}
