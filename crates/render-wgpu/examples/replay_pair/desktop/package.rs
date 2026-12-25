//! Exercise only regular binaries extracted from a local Windows package.
//! The launcher owns the private desktops, profiles, server and evidence.
use super::*;
use std::{collections::BTreeSet, path::PathBuf};
use utility::{
    archive, disk,
    fixture::{directory, exact, pin, read},
};

fn location(args: &[String], target: &Path) -> Result<(PathBuf, PathBuf)> {
    let [id, profile, stamp, case] = args else {
        bail!("Expected run ID, build profile, package timestamp and scenario")
    };
    utility::validate_id(id)?;
    ensure!(matches!(profile.as_str(), "debug" | "release"));
    ensure!(matches!(
        case.as_str(),
        "demo" | "menu" | "survival" | "server" | "station"
    ));
    let n = stamp.parse::<u64>()?;
    ensure!(n != 0 && n.to_string() == *stamp);
    let build = target
        .join("native-package")
        .join(format!("{profile}-{stamp}"));
    Ok((target.join(format!("r10-native-{id}")), build))
}

fn contents(dir: &Path) -> Result<()> {
    exact(
        dir,
        BTreeSet::from(
            [
                "exa.exe",
                "exa-server.exe",
                "BUILD-INFO.txt",
                "SHA256SUMS.txt",
                "README.md",
                "licenses",
            ]
            .map(String::from),
        ),
    )?;
    let licenses = dir.join("licenses");
    let _held = directory(&licenses)?;
    exact(
        &licenses,
        crate::native_target::MEMBERS
            .iter()
            .filter_map(|name| name.strip_prefix("licenses/").map(String::from))
            .collect(),
    )?;
    let bytes = read(&dir.join("SHA256SUMS.txt"), 4096)?;
    let sums = crate::native_target::manifest(std::str::from_utf8(&bytes)?)
        .context("Invalid package manifest")?;
    for (name, expected) in sums {
        let limit = if name.ends_with(".exe") {
            512 << 20
        } else {
            16 << 20
        };
        let data = read(&dir.join(name), limit)?;
        ensure!(
            !data.is_empty() && sha256(&data) == expected,
            "Package digest mismatch for {name}"
        );
    }
    Ok(())
}

fn executable(
    root: &Path,
    build: &Path,
    dir: &Path,
    name: &str,
    profile: &str,
) -> Result<(File, String, PathBuf)> {
    let client = name == "exa";
    let receipt = records::parse(std::str::from_utf8(&read(
        &build.join(format!("{name}.build.json")),
        1 << 20,
    )?)?)?;
    // Receipts written before target_directory was recorded used the root target.
    let target = match receipt.get("target_directory") {
        Some(dir) => PathBuf::from(dir.as_str().context("Invalid build directory")?),
        None => root.join("target"),
    };
    ensure!(
        crate::native_target::local_build_dir(root, &target),
        "Unexpected build directory"
    );
    let artifact = &receipt["artifact"];
    let package = if client {
        "crates/native-desktop"
    } else {
        "crates/server"
    };
    let file = format!("{name}.exe");
    records::fields(
        artifact,
        &json!({
            "reason":"compiler-artifact",
            "manifest_path":path(&root.join(package).join("Cargo.toml"))?,
            "executable":path(&target.join(profile).join(&file))?
        }),
    )?;
    records::fields(&artifact["target"], &json!({"kind":["bin"],"name":name}))?;
    records::fields(
        &artifact["profile"],
        &json!({"test":false, "debug_assertions":profile=="debug", "opt_level": if profile=="debug" {"0"} else {"3"}}),
    )?;
    let features = artifact["features"].as_array().context("No features")?;
    if client {
        ensure!(
            features.iter().any(|s| s == "desktop")
                && features.iter().all(|s| s == "desktop" || s == "default")
        );
    } else {
        ensure!(features.is_empty());
    }
    let exe = dir.join(file);
    local(&exe)?;
    let hold = File::options().read(true).share_mode(1).open(&exe)?;
    let bytes = read(&exe, 512 << 20)?;
    ensure!(bytes.starts_with(b"MZ"));
    let hash = sha256(&bytes);
    ensure!(receipt["sha256"] == hash, "Package executable mismatch");
    Ok((hold, hash, target))
}

fn record(log: &str, prefix: &str) -> Result<Value> {
    let mut lines = log.lines().filter_map(|l| l.strip_prefix(prefix));
    let result = records::parse(lines.next().context("Missing capture report")?)?;
    ensure!(lines.next().is_none(), "Duplicate capture report");
    Ok(result)
}

fn inspect(log: &str, case: &str) -> Result<Value> {
    ensure!(
        log.lines().any(|l| l.starts_with("Graphics adapter ")
            && l.contains(ADAPTER)
            && l.contains("Vulkan")),
        "Wrong adapter"
    );
    ensure!(
        !log.contains("Audio output unavailable")
            && !log.contains("exa failed:")
            && !log.contains("panicked at")
    );
    let distant = record(log, "CAPTURE_DISTANT=")?;
    let mut ground = Value::Null;
    if case != "menu" {
        ground = record(log, "CAPTURE_GROUND=")?;
        let count = |name: &str| ground[name].as_u64().context("Invalid ground counter");
        let batches = count("batches")?;
        let singles = count("individual")?;
        let instances = count("instances")?;
        ensure!(singles.checked_add(instances) == Some(count("published")?));
        ensure!(
            batches <= instances
                && (batches == 0) == (instances == 0)
                && (instances == 0 || singles == 0)
        );
    } else {
        ensure!(!log.contains("CAPTURE_GROUND="));
    }
    if matches!(case, "survival" | "reopen" | "server" | "station") {
        records::fields(
            &distant,
            &json!({"loaded_sections":392, "near_current":392, "roots_total":81, "wanted":581, "columns_total":82944}),
        )?;
        let columns = distant["covered_columns"]
            .as_u64()
            .context("Missing coverage")?;
        let ratio = distant["coverage_ratio"]
            .as_f64()
            .context("Missing coverage ratio")?;
        ensure!(columns <= 82944 && (ratio - columns as f64 / 82944.).abs() < 1e-10);
        if distant["full"]
            .as_bool()
            .context("Missing completion flag")?
        {
            records::fields(
                &distant,
                &json!({"uploaded":581, "roots_covered":81, "covered_columns":82944,
                "in_flight":0, "pending":0,"ready":0, "outdated":0, "staged":0}),
            )?;
        }
    }
    Ok(json!({"ground":ground,"distant":distant}))
}

fn launch(exe: &Path, root: &Path, case: &str, result: &mut Value) -> Result<()> {
    let dir = root.join(case);
    fs::create_dir(&dir)?;
    let user = root.join("user");
    let shot = dir.join("screen.png");
    let name = native::random_name()?;
    let child = super::super::environment(&user, ADAPTER, &name)?;
    let app = path(exe)?;
    let mut argv = vec![app, "--capture", path(&shot)?, "--capture-frames", "128"];
    let cert = root.join("server.der");
    let address;
    match case {
        "menu" => {}
        "demo" => argv.push("--demo"),
        "survival" | "reopen" | "station" => argv.extend(["--singleplayer", "--survival"]),
        "server" => {
            address = String::from_utf8(read(&root.join("address"), 64)?)?;
            ensure!(address.parse::<std::net::SocketAddr>()?.ip().is_loopback());
            argv.extend(["--connect", "--server", &address, "--cert", path(&cert)?]);
        }
        _ => bail!("Unexpected package scenario"),
    }
    let cmd = command(&argv)?;
    let report = &mut result[case];
    *report = json!({"host":"wgpu","mode":"native-package","command":cmd,"timeout":false});
    native::run(app, &cmd, &name, &child, &dir, report, None)?;
    let bytes = read(&shot, 8 << 20)?;
    audit::pixels(&bytes, [1280, 800])?;
    report["png"] = json!(sha256(&bytes));
    let log = String::from_utf8(read(&dir.join("stdout.log"), 4 << 20)?)?;
    report["capture"] = inspect(&log, case)?;
    Ok(())
}

fn stopped(run: &Path, remote: bool) -> Result<Value> {
    let user = run.join("user");
    let world = if remote {
        run.join("host/world.bin")
    } else {
        user.join("world3d.bin")
    };
    let _held = pin(world.parent().unwrap())?;
    let _world = disk::lock(&world.with_extension("bin.lock"))?;
    let _client = disk::lock(&user.join("client.uuid.lock"))?;
    let id = read(&user.join("client.uuid"), 37)?;
    let key = id
        .strip_suffix(b"\n")
        .context("Malformed client identity")?;
    archive::canonical(key)?;
    let data = read(&world, 1 << 20)?;
    let generation = std::str::from_utf8(world::files::generation(&data)?)?;
    for (ext, magic) in archive::KINDS {
        let dir = world.with_extension(ext);
        let _dir = directory(&dir)?;
        let bytes = read(&dir.join(format!("{generation}.rkyv")), 32 << 20)?;
        let body = archive::payload(&bytes, magic)?;
        if ext == "players" {
            archive::player(body, key)?;
        } else {
            ensure!(body.windows(36).any(|b| b == generation.as_bytes()));
        }
    }
    Ok(
        json!({"identity":sha256(key),"manifest":sha256(&data),"generation":sha256(generation.as_bytes()),"archives":5,"unlocked":true}),
    )
}

fn exercise(dir: &Path, run: &Path, case: &str, report: &mut Value) -> Result<()> {
    let exe = dir.join("exa.exe");
    fs::create_dir(run.join("user"))?;
    if case == "station" {
        report["saved"] =
            operation::packaged(&run.join("user"), || launch(&exe, run, case, report))?;
    } else if case == "server" {
        let world = run.join("host");
        fs::create_dir(&world)?;
        let host = drops::Host::start(&dir.join("exa-server.exe"), run, &world)?;
        report["server_pid"] = json!(host.pid());
        let result = launch(&exe, run, case, report);
        let shutdown = host.stop();
        result?;
        shutdown?;
        report["saved"] = stopped(run, true)?;
    } else {
        launch(&exe, run, case, report)?;
        if case == "survival" {
            report["saved"] = stopped(run, false)?;
            launch(&exe, run, "reopen", report)?;
            report["restored"] = stopped(run, false)?;
            ensure!(report["saved"]["identity"] == report["restored"]["identity"]);
            ensure!(report["saved"]["generation"] != report["restored"]["generation"]);
        }
    }
    contents(dir)?;
    Ok(())
}

pub(in super::super) fn run(args: &[String]) -> Result<()> {
    ensure!(env::var("EXA_R10_ADAPTER")? == ADAPTER);
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let (run, build) = location(args, &root.join("target"))?;
    let profile = &args[1];
    let dir = build.join(format!("exa-{profile}-windows-x86_64"));
    let _pins = pin(&dir)?;
    contents(&dir)?;
    let (_app, client, client_dir) = executable(root, &build, &dir, "exa", profile)?;
    let (_server, server, server_dir) = executable(root, &build, &dir, "exa-server", profile)?;
    ensure!(client_dir == server_dir, "Mixed package build directories");
    fs::create_dir(&run)?;
    let mut report =
        json!({"profile":profile,"scenario":args[3],"client_sha256":client,"server_sha256":server});
    let status = exercise(&dir, &run, &args[3], &mut report);
    save(&run.join("native-package.json"), &mut report, &status)?;
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbid_path_components_and_unknown_modes() {
        let args = ["9b92414d3d7747b181a28ae08e421dc8", "debug", "4321", "demo"].map(String::from);
        let valid = |args: &[String]| location(args, Path::new("target")).is_ok();
        assert!(valid(&args));
        for (i, bad) in [
            (0, "."),
            (1, "../debug"),
            (2, "+4321"),
            (2, "0004"),
            (2, "0"),
            (3, "--connect"),
        ] {
            let mut other = args.clone();
            other[i] = bad.into();
            assert!(!valid(&other));
        }
    }

    #[test]
    fn reject_missing_duplicate_and_impossible_counts() {
        let log=format!("Graphics adapter {ADAPTER} Vulkan\nCAPTURE_DISTANT={{}}\nCAPTURE_GROUND={{\"published\":4,\"individual\":4,\"batches\":0,\"instances\":0}}\n");
        assert!(inspect(&log, "demo").is_ok());
        assert!(inspect(&log, "menu").is_err());
        assert!(inspect(&log, "server").is_err());
        for bad in [
            log.repeat(2),
            log.replacen(":4,", ":3,", 1),
            log.replace("Vulkan", "Other"),
            log.replace("DISTANT", "INCOMPLETE"),
        ] {
            assert!(inspect(&bad, "demo").is_err());
        }
    }
}
