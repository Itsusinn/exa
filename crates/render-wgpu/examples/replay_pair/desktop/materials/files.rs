use super::*;

pub(super) fn receipt(dir: &Path) -> Result<Value> {
    let raw = world::read(&dir.with_extension("build.json"), 1 << 20)?;
    records::parse(std::str::from_utf8(&raw)?)
}

// Subsequent Cargo builds may hit the cache. Match artifact, features, profile and hash except for fresh.
pub(super) fn identity(mut build: Value) -> Result<Value> {
    ensure!(build["artifact"]["fresh"].is_boolean());
    build["artifact"]["fresh"] = Value::Null;
    Ok(build)
}

pub(super) fn image(repo: &Path, exe: &Path, build: &Value) -> Result<()> {
    local(exe.parent().context("missing debug directory")?)?;
    let bytes = world::read(exe, 512 << 20)?;
    check_build(Mode::World, build, repo, exe, &bytes)?;
    for marker in [menu::PROFILE, "EXA_MATERIAL_FRAME"] {
        ensure!(
            bytes.windows(marker.len()).any(|w| w == marker.as_bytes()),
            "client lacks {marker}"
        );
    }
    let main = repo
        .join("crates/native-desktop")
        .join("src")
        .join("main.rs");
    let artifact = &build["artifact"];
    ensure!(artifact["target"]["src_path"] == path(&main)?);
    ensure!(artifact["filenames"][0] == path(exe)?);
    Ok(())
}

// Bound legacy fs::read inputs and hold FILE_SHARE_READ until the review ends.
fn pin(path: &Path, limit: u64) -> Result<File> {
    local(path)?;
    let file = File::options().read(true).share_mode(1).open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= limit,
        "invalid evidence {}",
        path.display()
    );
    Ok(file)
}

fn offline_user(dir: &Path, mode: Mode, depth: usize, left: &mut usize) -> Result<()> {
    local(dir)?;
    for entry in fs::read_dir(dir)? {
        *left = left.checked_sub(1).context("too many evidence entries")?;
        let entry = entry?;
        local(&entry.path())?;
        let name = entry.file_name();
        let ty = entry.file_type()?;
        match (depth, name.to_str().context("invalid file name")?) {
            (0, "settings.cfg") if mode == Mode::Menu && ty.is_file() => {}
            (0, ".cache") | (1, "AMD") | (2, "VkCache" | "DxcCache") if ty.is_dir() => {
                offline_user(&entry.path(), mode, depth + 1, left)?;
            }
            (3, file) if ty.is_file() => {
                let stem = file.strip_suffix(".parc").context("unknown driver cache")?;
                ensure!(
                    !stem.is_empty() && stem.bytes().all(|b| b.is_ascii_hexdigit() || b == b'.')
                );
            }
            _ => bail!("unexpected user file"),
        }
    }
    Ok(())
}

pub(super) fn guard(mode: Mode, dir: &Path) -> Result<Vec<File>> {
    local(dir)?;
    // The single-player verifier bounds its own reads and checks the tree, archives and locks.
    if mode == Mode::World {
        return Ok(Vec::new());
    }
    let (name, _, shots) = route(mode);
    let report = format!("{name}.json");
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        local(&entry.path())?;
        let file = entry.file_name();
        let key = file.to_str().context("invalid file name")?;
        let ty = entry.file_type()?;
        ensure!(
            ty.is_dir() && matches!(key, "user" | "out")
                || ty.is_file() && (matches!(key, "stdout.log" | "exit.txt") || key == report),
            "unexpected run file {key}"
        );
    }
    let out = dir.join("out");
    let user = dir.join("user");
    local(&out)?;
    offline_user(&user, mode, 0, &mut 16_384)?;
    let mut files = vec![
        pin(&dir.join("stdout.log"), 16 << 20)?,
        pin(&dir.join("exit.txt"), 8)?,
        pin(&out.join("result.json"), 8192)?,
    ];
    ensure!(world::read(&dir.join("exit.txt"), 8)? == b"0\n");
    let events = out.join("events.jsonl");
    files.push(pin(&events, 4 << 20)?);
    let log = world::read(&events, 4 << 20)?;
    ensure!(log.ends_with(b"\n"));
    let mut rows = std::str::from_utf8(&log)?.lines();
    ensure!(rows.clone().count() <= 16384 && rows.all(|line| line.len() <= 8192));
    for name in shots {
        files.push(pin(&out.join(name), 8 << 20)?);
    }
    if mode == Mode::Menu {
        files.push(pin(&user.join("settings.cfg"), 8192)?);
    }
    Ok(files)
}
