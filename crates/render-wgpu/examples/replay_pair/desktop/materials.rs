//! Review three captures from one build. Legacy captures without material logs remain independently verifiable.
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
        Mode::Quality => ("native-quality", quality::PROFILE, &quality::SHOTS),
        Mode::Menu => ("native-menu", menu::PROFILE, MENU),
        Mode::World => ("native-world", world::PROFILE, WORLD),
        Mode::Horizon => ("native-horizon", horizon::PROFILE, &horizon::SHOTS),
        Mode::Aid => ("native-aid", aid::PROFILE, &aid::SHOTS),
        Mode::Life => ("native-life", life::PROFILE, &life::SHOTS),
        Mode::Industry => ("native-industry", industry::PROFILE, &industry::SHOTS),
        Mode::Utility => ("native-utility", utility::PROFILE, &utility::SHOTS),
        Mode::Station => ("native-station", station::PROFILE, &station::SHOTS),
        Mode::Operation => ("native-operation", operation::PROFILE, &operation::SHOTS),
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

// Roaming logs only a readback flag. Locate frames by input boundaries and use the result file for image order.
// Single-player checks stage, file, presentation number and draw count on every frame.
fn frames(mode: Mode, audit: &Value, stdout: &str) -> Result<()> {
    let expected = match mode {
        Mode::Demo => DEMO,
        Mode::Quality => bail!("review the quality run independently"),
        Mode::Menu => &[],
        Mode::World => WORLD,
        Mode::Horizon => bail!("review the horizon independently"),
        Mode::Life | Mode::Aid => bail!("review survival independently"),
        Mode::Industry => bail!("review the industrial sandbox independently"),
        Mode::Utility => bail!("review survival utilities independently"),
        Mode::Station | Mode::Operation => bail!("station runs require a separate review"),
    };
    let mut seen = 0;
    let mut last = 0;
    for line in stdout.lines().filter(|s| s.contains("EXA_MATERIAL_FRAME")) {
        let name = *expected.get(seen).context("extra material record")?;
        let body = line
            .strip_prefix("EXA_MATERIAL_FRAME ")
            .context("invalid material record prefix")?;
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
            "presentation, material state or draw count differs for {name}"
        );
        last = frame.present;
        seen += 1;
    }
    ensure!(seen == expected.len(), "incomplete material readbacks");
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
    let desktop = report["desktop"].as_str().context("missing desktop")?;
    let suffix = desktop
        .strip_prefix("exa-r10-")
        .context("desktop is not isolated")?;
    tag(Mode::World, &[suffix.to_owned()])?;
    Ok(desktop.to_owned())
}

fn check_review(mode: Mode, raw: &[u8], report: &Value, stdout: &[u8]) -> Result<()> {
    // Compare bytes in launcher format to avoid another floating-point round trip.
    ensure!(
        serde_json::to_vec_pretty(report)? == raw
            && report["sha256"]["stdout.log"] == sha256(stdout),
        "capture, hash or audit result mismatch"
    );
    frames(mode, &report["audit"], std::str::from_utf8(stdout)?)
}

#[test]
#[ignore = "requires three new captures and their window-check exa.exe in this tree"]
fn review_captured_materials() -> Result<()> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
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
        ensure!(runs.insert(id), "three distinct run IDs required");
        let (name, _, _) = route(mode);
        let build = files::receipt(&dir)?;
        if builds.is_none() {
            files::image(repo, &exe, &build)?;
        }
        let identity = files::identity(build.clone())?;
        ensure!(
            builds.get_or_insert_with(|| identity.clone()) == &identity,
            "capture builds differ"
        );
        let _guards = files::guard(mode, &dir)?;
        let raw = world::read(&dir.join(format!("{name}.json")), 1 << 20)?;
        let mut report = records::parse(std::str::from_utf8(&raw)?)?;
        ensure!(desktops.insert(launch(mode, &dir, &exe, &build, &report)?));
        match mode {
            Mode::Demo => audit::verify(&dir, &mut report),
            Mode::Menu => menu::verify(&dir, &mut report),
            Mode::Quality => bail!("review the quality run independently"),
            Mode::World => world::verify(&dir, &mut report),
            Mode::Horizon => bail!("review the horizon independently"),
            Mode::Life | Mode::Aid => bail!("review survival independently"),
            Mode::Industry => bail!("review the industrial sandbox independently"),
            Mode::Utility => bail!("review survival utilities independently"),
            Mode::Station | Mode::Operation => bail!("station runs require a separate review"),
        }
        .with_context(|| format!("review {name}"))?;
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
