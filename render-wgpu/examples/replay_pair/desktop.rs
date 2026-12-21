//! 正式客户端的离线实窗验收。只借用回放器的桌面与进程管理。
use super::{command, native, path, records, save};
use anyhow::{bail, ensure, Context, Result};
use exa_render_scene::sha256;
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
#[cfg(test)]
#[path = "desktop/tests.rs"]
mod tests;

const ADAPTER: &str = "AMD Radeon RX 7900 XTX";

fn tag(args: &[String]) -> Result<&str> {
    let [id] = args else {
        bail!("用法 replay_pair --native-window NEW_32_HEX_ID")
    };
    ensure!(
        id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()),
        "需要全新的 32 位十六进制标识"
    );
    Ok(id)
}

fn local(p: &Path) -> Result<()> {
    ensure!(
        p.symlink_metadata()?.file_attributes() & 0x400 == 0,
        "拒绝重解析点 {}",
        p.display()
    );
    Ok(())
}

// 只比较构建记录中的路径，不按记录打开文件。程序固定在本树 target/debug。
fn check_build(build: &Value, repo: &Path, exe: &Path, bytes: &[u8]) -> Result<()> {
    let artifact = &build["artifact"];
    records::fields(
        artifact,
        &json!({
            "reason":"compiler-artifact", "executable":path(exe)?,
            "manifest_path":path(&repo.join("native-desktop").join("Cargo.toml"))?
        }),
    )?;
    records::fields(&artifact["target"], &json!({"kind":["bin"],"name":"exa"}))?;
    let features = artifact["features"].as_array().context("缺少构建特性")?;
    // check.rs 专属的事件名。即使构建后恰好换成普通版再取哈希，也不启动。
    let marker = b"focus-left-motion-W";
    ensure!(
        features.iter().any(|s| s == "window-check")
            && features.iter().any(|s| s == "desktop")
            && artifact["profile"]["test"] == false
            && bytes.starts_with(b"MZ")
            && build["sha256"] == sha256(bytes)
            && bytes.windows(marker.len()).any(|s| s == marker),
        "需要与本次 window-check 构建记录匹配的 exa.exe"
    );
    Ok(())
}

fn environment(dir: &Path, desktop: &str) -> Result<Vec<u16>> {
    let root = env::var("SYSTEMROOT")?;
    let user = dir.join("user");
    let mut vars = BTreeMap::from([
        ("SYSTEMROOT", root.clone()),
        ("WINDIR", root),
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
    let mut block = Vec::new();
    for (key, value) in vars {
        block.extend(format!("{key}={value}\0").encode_utf16());
    }
    block.push(0);
    Ok(block)
}

pub(super) fn run(args: &[String]) -> Result<()> {
    let id = tag(args)?;
    ensure!(env::var("EXA_R10_ADAPTER")? == ADAPTER, "需要指定实测显卡");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let target = repo.join("target");
    let dir = target.join(format!("r10-native-{id}"));
    let receipt = dir.with_extension("build.json");
    let exe = target.join("debug").join("exa.exe");
    for p in [&target, &target.join("debug"), &exe, &receipt] {
        local(p)?;
    }
    let build = records::parse(&fs::read_to_string(receipt)?)?;
    // FILE_SHARE_READ。校验至 Job 清空前持续持有，拒绝中间被普通版覆盖或替换。
    let mut image = File::options().read(true).share_mode(1).open(&exe)?;
    let mut bytes = Vec::new();
    image.read_to_end(&mut bytes)?;
    check_build(&build, repo, &exe, &bytes)?;
    drop(bytes);

    fs::create_dir(&dir).context("运行目录必须全新")?;
    fs::create_dir(dir.join("user"))?;
    let desktop = native::random_name()?;
    let block = environment(&dir, &desktop)?;
    let args = [path(&exe)?, "--demo"];
    let cmd = command(&args)?;
    // native::run 对 wgpu 强制窗口 PID 等于启动 PID。独立模式不生成回放报告。
    let mut report = json!({
        "host":"wgpu", "mode":"native-window", "profile":"exa-desktop-demo-v1",
        "build":build, "command":args, "desktop":desktop, "adapter":ADAPTER,
        "run":path(&dir)?, "timeout_seconds":native::LIMIT, "timeout":false, "passed":false
    });
    println!("{}", dir.display());
    let status = native::run(args[0], &cmd, &desktop, &block, &dir, &mut report, None)
        .and_then(|()| audit::verify(&dir, &mut report));
    save(&dir.join("native-window.json"), &mut report, &status)?;
    status
}
