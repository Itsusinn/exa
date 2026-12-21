//! 只读复核三轮同构建实录。原验收仍可独立审核不含材质日志的旧记录。
use super::*;
use std::collections::BTreeSet;

#[path = "materials/files.rs"]
mod files;
#[path = "materials/tests.rs"]
mod tests;

const DEMO: &[&str] = &["before.png", "after.png"];
const MENU: &[&str] = &[
    "home.png",
    "river.png",
    "single.png",
    "multiplayer.png",
    "settings.png",
    "small.png",
];
const WORLD: &[&str] = &[
    "hud.png",
    "inventory.png",
    "body.png",
    "craft.png",
    "chat.png",
    "reopen.png",
];

fn route(mode: Mode) -> (&'static str, &'static str, &'static [&'static str]) {
    match mode {
        Mode::Demo => ("native-window", "exa-desktop-demo-v1", DEMO),
        Mode::Menu => ("native-menu", menu::PROFILE, MENU),
        Mode::World => ("native-world", world::PROFILE, WORLD),
        Mode::Industry => ("native-industry", industry::PROFILE, &industry::SHOTS),
        Mode::Utility => ("native-utility", utility::PROFILE, &utility::SHOTS),
        Mode::Station => ("native-station", station::PROFILE, &station::SHOTS),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    present: u64,
    png: String,
    ready: bool,
    enabled: bool,
    solid: u64,
}

// 漫游事件只有回读布尔值。原审核依输入边界定位两帧，结果文件固定图片顺序。
// 单人则由原审核逐帧核定阶段、文件名、呈现号和绘制数。
fn frames(mode: Mode, audit: &Value, stdout: &str) -> Result<()> {
    let expected = match mode {
        Mode::Demo => DEMO,
        Mode::Menu => &[],
        Mode::World => WORLD,
        Mode::Industry => bail!("工业沙盒须独立复核"),
        Mode::Utility => bail!("生存供水供电须独立复核"),
        Mode::Station => bail!("station runs require a separate review"),
    };
    let mut seen = 0;
    let mut last = 0;
    for line in stdout.lines().filter(|s| s.contains("EXA_MATERIAL_FRAME")) {
        let name = *expected.get(seen).context("多余材质记录")?;
        let body = line
            .strip_prefix("EXA_MATERIAL_FRAME ")
            .context("材质记录前缀异常")?;
        ensure!(body.len() <= 512 && body.starts_with('{'));
        let frame: Frame = serde_json::from_str(body)?;
        let shot = if mode == Mode::Demo {
            &audit[["before", "after"][seen]]
        } else {
            &audit["shots"][name]
        };
        ensure!(
            frame.png == name
                && frame.present > last
                && shot["present"] == frame.present
                && frame.ready
                && frame.enabled
                && frame.solid > 0
                && shot["solid"] == frame.solid,
            "{name} 的呈现、材质状态或绘制数与事件不符"
        );
        last = frame.present;
        seen += 1;
    }
    ensure!(seen == expected.len(), "材质回读记录不完整");
    Ok(())
}

fn launch(mode: Mode, dir: &Path, exe: &Path, build: &Value, report: &Value) -> Result<String> {
    let (name, profile, _) = route(mode);
    let mut args = vec![path(exe)?];
    if mode == Mode::Demo {
        args.push("--demo");
    }
    records::fields(
        report,
        &json!({"host":"wgpu","mode":name,"profile":profile,"adapter":ADAPTER,
            "run":path(dir)?,"command":args,"build":build,"passed":true,
            "timeout":false,"timeout_seconds":native::LIMIT,"exit":0,"window_exit":0}),
    )?;
    ensure!(report.get("error").is_none());
    let desktop = report["desktop"].as_str().context("缺少桌面")?;
    let suffix = desktop.strip_prefix("exa-r10-").context("非隔离桌面")?;
    tag(Mode::World, &[suffix.to_owned()])?;
    Ok(desktop.to_owned())
}

fn check_review(mode: Mode, raw: &[u8], report: &Value, stdout: &[u8]) -> Result<()> {
    // 按启动器的写法逐字节比较，避免把浮点数再解析一次造成误差。
    ensure!(
        serde_json::to_vec_pretty(report)? == raw
            && report["sha256"]["stdout.log"] == sha256(stdout),
        "实录、哈希或重算结果不符"
    );
    frames(mode, &report["audit"], std::str::from_utf8(stdout)?)
}

#[test]
#[ignore = "需要本树三轮新实窗原件和对应的验收版 exa.exe"]
fn review_captured_materials() -> Result<()> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let target = repo.join("target");
    let exe = target.join("debug").join("exa.exe");
    for p in target.ancestors().collect::<Vec<_>>().into_iter().rev() {
        local(p)?;
    }
    let mut builds = None;
    let mut desktops = BTreeSet::new();
    let mut runs = BTreeSet::new();
    for (mode, key) in [
        (Mode::Demo, "EXA_R10_WINDOW_ID"),
        (Mode::Menu, "EXA_R10_MENU_ID"),
        (Mode::World, "EXA_R10_WORLD_ID"),
    ] {
        let id = env::var(key)?;
        tag(Mode::World, std::slice::from_ref(&id))?;
        let dir = target.join(format!("r10-native-{id}"));
        ensure!(runs.insert(id), "三轮必须使用不同标识");
        let (name, _, _) = route(mode);
        let build = files::receipt(&dir)?;
        if builds.is_none() {
            files::image(repo, &exe, &build)?;
        }
        let identity = files::identity(build.clone())?;
        ensure!(
            builds.get_or_insert_with(|| identity.clone()) == &identity,
            "三轮构建不一致"
        );
        let _guards = files::guard(mode, &dir)?;
        let raw = world::read(&dir.join(format!("{name}.json")), 1 << 20)?;
        let mut report = records::parse(std::str::from_utf8(&raw)?)?;
        ensure!(desktops.insert(launch(mode, &dir, &exe, &build, &report)?));
        match mode {
            Mode::Demo => audit::verify(&dir, &mut report),
            Mode::Menu => menu::verify(&dir, &mut report),
            Mode::World => world::verify(&dir, &mut report),
            Mode::Industry => bail!("工业沙盒须独立复核"),
            Mode::Utility => bail!("生存供水供电须独立复核"),
            Mode::Station => bail!("station runs require a separate review"),
        }
        .with_context(|| format!("重审 {name}"))?;
        let stdout = world::read(&dir.join("stdout.log"), 16 << 20)?;
        check_review(mode, &raw, &report, &stdout)?;
        println!(
            "{name} {} {} {}",
            dir.display(),
            build["sha256"],
            report["sha256"]
        );
    }
    Ok(())
}
