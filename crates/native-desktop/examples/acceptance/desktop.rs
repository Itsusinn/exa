//! Single-player window checks use a local server. Demo and menu checks run offline.
use super::{command, native, path, records, save};
use anyhow::{bail, ensure, Context, Result};
use ring::digest;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io::Read,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

#[path = "desktop/audit.rs"]
mod audit;
#[path = "desktop/drops.rs"]
pub(super) mod drops;
#[path = "desktop/horizon.rs"]
mod horizon;
#[path = "desktop/industry.rs"]
mod industry;
#[cfg(test)]
#[path = "desktop/materials.rs"]
mod materials;
#[path = "desktop/menu.rs"]
mod menu;
#[path = "desktop/package.rs"]
pub(super) mod package;
#[path = "desktop/station.rs"]
mod station;
#[path = "desktop/storage.rs"]
mod storage;
#[cfg(test)]
#[path = "desktop/tests.rs"]
mod tests;
#[path = "desktop/world.rs"]
mod world;

const ADAPTER: &str = "AMD Radeon RX 7900 XTX";

fn sha256(bytes: &[u8]) -> String {
    digest::digest(&digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Demo,
    Menu,
    World,
    Industry,
    Horizon,
}

fn tag(mode: Mode, args: &[String]) -> Result<&str> {
    let [id] = args else {
        bail!("native window mode takes one run ID")
    };
    ensure!(
        id.len() == 32
            && id
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && (mode == Mode::Demo || !c.is_ascii_uppercase())),
        "fresh 32-digit hex ID required, lowercase for menu and single-player"
    );
    Ok(id)
}

fn local(p: &Path) -> Result<()> {
    ensure!(
        p.symlink_metadata()?.file_attributes() & 0x400 == 0,
        "reparse point rejected at {}",
        p.display()
    );
    Ok(())
}

// Compare recorded paths without opening them. The executable is fixed under target/debug.
fn check_build(mode: Mode, build: &Value, repo: &Path, exe: &Path, bytes: &[u8]) -> Result<()> {
    let artifact = &build["artifact"];
    records::fields(
        artifact,
        &json!({
            "reason":"compiler-artifact", "executable":path(exe)?,
            "manifest_path":path(&repo.join("crates/native-desktop").join("Cargo.toml"))?
        }),
    )?;
    records::fields(&artifact["target"], &json!({"kind":["bin"],"name":"exa"}))?;
    let features = artifact["features"]
        .as_array()
        .context("missing build features")?;
    // Use check.rs event markers to detect a regular binary substituted before hashing.
    let marker = b"focus-left-motion-W";
    ensure!(
        features.iter().any(|s| s == "window-check")
            && features.iter().any(|s| s == "mcp")
            && features.iter().any(|s| s == "desktop")
            && artifact["profile"]["test"] == false
            && bytes.starts_with(b"MZ")
            && build["sha256"] == sha256(bytes)
            && bytes.windows(marker.len()).any(|s| s == marker),
        "requires exa.exe matching the current window-check build record"
    );
    let profile = match mode {
        Mode::Demo => return Ok(()),
        Mode::Menu => menu::PROFILE,
        Mode::World => world::PROFILE,
        Mode::Industry => industry::PROFILE,
        Mode::Horizon => horizon::PROFILE,
    };
    ensure!(
        bytes
            .windows(profile.len())
            .any(|s| s == profile.as_bytes()),
        "missing validation marker {profile}"
    );
    Ok(())
}

fn environment(mode: Mode, dir: &Path, desktop: &str) -> Result<Vec<u16>> {
    child_environment(mode, dir, desktop, None)
}

fn child_environment(
    mode: Mode,
    dir: &Path,
    desktop: &str,
    identity: Option<&Path>,
) -> Result<Vec<u16>> {
    let root = env::var("SYSTEMROOT")?;
    let user = dir.join("user");
    let mut vars = BTreeMap::from([
        ("SYSTEMROOT", root.clone()),
        ("WINDIR", root),
        ("EXA_MCP", "1".to_owned()),
        ("EXA_MCP_ROOT", path(dir)?.to_owned()),
        ("EXA_R10_ADAPTER", ADAPTER.to_owned()),
        ("EXA_R10_DESKTOP", desktop.to_owned()),
        ("EXA_R10_WINDOW_CHECK", path(&dir.join("out"))?.to_owned()),
    ]);
    for key in [
        "USERPROFILE",
        "HOME",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
    ] {
        vars.insert(key, path(&user)?.to_owned());
    }
    for (key, file) in [
        ("EXA_SAVE_PATH", "world3d.bin"),
        ("EXA_CERT_PATH", "cert.der"),
        ("EXA_SETTINGS_PATH", "settings.cfg"),
        ("EXA_IDENTITY_PATH", "client.uuid"),
        ("EXA_COLUMN_DESIGN_PATH", "column-design.json"),
    ] {
        vars.insert(key, path(&user.join(file))?.to_owned());
    }
    if let Some(identity) = identity {
        ensure!(mode == Mode::Demo);
        vars.insert("EXA_R10_NATIVE_DROPS", "1".to_owned());
        vars.insert("EXA_IDENTITY_PATH", path(identity)?.to_owned());
    } else if mode == Mode::Menu {
        vars.insert("EXA_R10_NATIVE_MENU", "1".to_owned());
    } else if mode == Mode::World {
        vars.insert("EXA_R10_NATIVE_WORLD", "1".to_owned());
    } else if mode == Mode::Horizon {
        vars.insert("EXA_R10_NATIVE_HORIZON", "1".to_owned());
    } else if mode == Mode::Industry {
        vars.insert("EXA_R10_NATIVE_INDUSTRY", "1".to_owned());
    }
    let mut block = Vec::new();
    for (key, value) in vars {
        block.extend(format!("{key}={value}\0").encode_utf16());
    }
    block.push(0);
    Ok(block)
}

fn run_client(
    exe: &str,
    cmd: &str,
    desktop: &str,
    block: &[u16],
    dir: &Path,
    report: &mut Value,
    profile: &str,
) -> Result<()> {
    native::run(exe, cmd, desktop, block, dir, report, Some(profile))?;
    let log = storage::fixture::read(&dir.join("stdout.log"), 16 << 20)?;
    records::started(std::str::from_utf8(&log)?, profile)
}

pub(super) fn run(mode: Mode, args: &[String]) -> Result<()> {
    let id = tag(mode, args)?;
    ensure!(
        env::var("EXA_R10_ADAPTER")? == ADAPTER,
        "specified test adapter required"
    );
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let target = repo.join("target");
    let dir = target.join(format!("r10-native-{id}"));
    let receipt = dir.with_extension("build.json");
    if matches!(mode, Mode::Industry | Mode::Horizon) {
        let logs = dir.with_extension("logs");
        local(&logs)?;
        ensure!(logs.is_dir(), "missing isolated log directory for this run");
    }
    let exe = target.join("debug").join("exa.exe");
    for p in target.ancestors() {
        local(p)?;
    }
    for p in [&target.join("debug"), &exe, &receipt] {
        local(p)?;
    }
    let build = records::parse(std::str::from_utf8(&world::read(&receipt, 1 << 20)?)?)?;
    // Hold FILE_SHARE_READ through Job cleanup to prevent replacement with a regular executable.
    let mut image = File::options().read(true).share_mode(1).open(&exe)?;
    ensure!(image.metadata()?.len() <= 512 << 20, "executable too large");
    let mut bytes = Vec::new();
    image.read_to_end(&mut bytes)?;
    check_build(mode, &build, repo, &exe, &bytes)?;
    drop(bytes);

    fs::create_dir(&dir).context("run directory must be new")?;
    local(&dir)?;
    fs::create_dir(dir.join("user"))?;
    local(&dir.join("user"))?;
    let desktop = native::random_name()?;
    let block = environment(mode, &dir, &desktop)?;
    let exe = path(&exe)?;
    let (route, profile, args): (_, _, &[&str]) = match mode {
        Mode::Demo => ("window", "exa-desktop-demo-v1", &[exe, "--demo"]),
        Mode::Menu => ("menu", menu::PROFILE, &[exe]),
        Mode::World => ("world", world::PROFILE, &[exe]),
        Mode::Horizon => ("horizon", horizon::PROFILE, &[exe]),
        Mode::Industry => ("industry", industry::PROFILE, &[exe]),
    };
    let name = format!("native-{route}");
    let cmd = command(args)?;
    let mut report = json!({
        "host":"wgpu", "mode":name, "profile":profile,
        "build":build, "command":args, "desktop":desktop, "adapter":ADAPTER,
        "run":path(&dir)?, "timeout_seconds":native::LIMIT, "timeout":false, "passed":false
    });
    println!("{}", dir.display());
    let status =
        run_client(exe, &cmd, &desktop, &block, &dir, &mut report, route).and_then(
            |()| match mode {
                Mode::Demo => audit::verify(&dir, &mut report),
                Mode::Menu => menu::verify(&dir, &mut report),
                Mode::World => world::verify(&dir, &mut report),
                Mode::Horizon => horizon::verify(&dir, &mut report),
                Mode::Industry => industry::verify(&dir, &mut report),
            },
        );
    save(&dir.join(format!("{name}.json")), &mut report, &status)?;
    status
}
