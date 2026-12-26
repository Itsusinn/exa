#!/usr/bin/env -S cargo +nightly -Zscript
---cargo
[package]
edition = "2024"
[dependencies]
clap = { version = "4.6", features = ["derive"] }
ring = "=0.17.14"
serde_json = "1"
walkdir = "2.5"
zip = { version = "=9.10.0", default-features = false, features = ["deflate-flate2-zlib-rs"] }
---
#[path = "support/native_notices.rs"]
mod native_notices;
#[cfg(test)]
#[path = "support/native_staging.rs"]
mod native_staging;
#[path = "support/native_target.rs"]
mod native_target;
mod support;

use clap::Parser;

use ring::digest::{SHA256, digest};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
use support::{Result, capture, hidden};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const DOCS: [(&str, &str); 4] = [
    ("README.md", "docs/r10/windows.md"),
    ("licenses/textures.md", "assets/textures/LICENSE.md"),
    (
        "licenses/texture-sources.json",
        "assets/textures/sources.json",
    ),
    (
        "licenses/LICENSE-IChemE",
        "crates/industry/assets/thermo/LICENSE-IChemE",
    ),
];

fn sha(bytes: &[u8]) -> String {
    use std::fmt::Write;
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .fold(String::new(), |mut s, b| {
            write!(&mut s, "{b:02x}").unwrap();
            s
        })
}

fn check_binary(bytes: &[u8]) -> Result {
    let header = bytes.get(60..64).ok_or("Missing DOS header")?;
    let pe = u32::from_le_bytes(header.try_into()?) as usize;
    if !bytes.starts_with(b"MZ")
        || !bytes
            .get(pe..)
            .is_some_and(|part| part.starts_with(b"PE\0\0\x64\x86"))
    {
        return Err("Expected a Windows x86-64 executable".into());
    }
    for marker in [
        "focus-left-motion-W",
        "exa-native-world-v",
        "EXA_R10_NATIVE_",
        "exa_godot.dll",
    ] {
        if bytes.windows(marker.len()).any(|s| s == marker.as_bytes()) {
            return Err(format!("Unexpected executable marker {marker}").into());
        }
    }
    Ok(())
}

fn artifact(
    log: &[u8],
    root: &Path,
    target: &Path,
    package: &str,
    name: &str,
    profile: &str,
) -> Result<Value> {
    let expected = target.join(profile).join(format!("{name}.exe"));
    let manifest = root.join(package).join("Cargo.toml");
    let mut found = None;
    let mut success = false;
    for line in log.split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
        let row: Value = serde_json::from_slice(line)?;
        if row["reason"] == "build-finished" {
            success = row["success"] == true;
        }
        if row["reason"] != "compiler-artifact" || row["executable"].is_null() {
            continue;
        }
        let features = row["features"].as_array().ok_or("No feature record")?;
        let valid = if package == "crates/desktop" {
            features.iter().any(|f| f == "desktop")
                && features.iter().all(|f| f == "default" || f == "desktop")
        } else {
            features.is_empty()
        };
        let p = &row["profile"];
        if found.is_some()
            || !valid
            || row["manifest_path"].as_str() != manifest.to_str()
            || row["executable"].as_str() != expected.to_str()
            || row["target"]["kind"] != serde_json::json!(["bin"])
            || row["target"]["name"] != name
            || p["test"] != false
            || p["debug_assertions"] != (profile == "debug")
            || p["opt_level"] != if profile == "debug" { "0" } else { "3" }
        {
            return Err(format!("Unexpected {name} artifact for {profile}").into());
        }
        found = Some(row);
    }
    if !success {
        return Err("Missing successful build completion".into());
    }
    found.ok_or_else(|| format!("Missing artifact for {name}").into())
}

const WINDOWS_GNU: &str = "x86_64-pc-windows-gnu";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Build {
    Native,
    Cross,
}

impl Build {
    fn output(self, target: &Path) -> std::path::PathBuf {
        match self {
            Self::Native => target.to_owned(),
            Self::Cross => target.join(WINDOWS_GNU),
        }
    }

    fn packages(self) -> &'static str {
        match self {
            Self::Native => "native-package",
            Self::Cross => "native-package-gnu",
        }
    }
}

fn build(
    root: &Path,
    target: &Path,
    dir: &Path,
    profile: &str,
    client: bool,
    build: Build,
) -> Result<Vec<u8>> {
    let (package, name, folder) = if client {
        ("exa-desktop", "exa", "crates/desktop")
    } else {
        ("exa-server", "exa-server", "crates/server")
    };
    let mut cmd = support::cargo(root);
    cmd.env("CARGO_TARGET_DIR", target).args([
        "+stable",
        "build",
        "--offline",
        "--locked",
        "--jobs",
        "2",
        "-p",
        package,
        "--bin",
        name,
        "--message-format=json-render-diagnostics",
    ]);
    if build == Build::Cross {
        cmd.args(["--target", WINDOWS_GNU]);
    }
    if client {
        cmd.args(["--features", "desktop"]);
    }
    if profile == "release" {
        cmd.arg("--release");
    }
    let log = capture(&mut cmd)?;
    fs::write(dir.join(format!("{name}.jsonl")), &log)?;
    let output = build.output(target);
    let receipt = artifact(&log, root, &output, folder, name, profile)?;
    let bytes = fs::read(output.join(profile).join(format!("{name}.exe")))?;
    check_binary(&bytes)?;
    let mut record =
        serde_json::json!({"artifact":receipt, "sha256":sha(&bytes), "target_directory":target});
    if build == Build::Cross {
        record["cross_target"] = Value::from(WINDOWS_GNU);
    }
    fs::write(
        dir.join(format!("{name}.build.json")),
        serde_json::to_vec_pretty(&record)?,
    )?;
    Ok(bytes)
}

type Files = Vec<(&'static str, Vec<u8>)>;

fn archive(file: &Path, prefix: &str, files: &Files) -> Result {
    let mut out = ZipWriter::new(File::create_new(file)?);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in files {
        out.start_file(format!("{prefix}/{name}"), options)?;
        out.write_all(data)?;
    }
    out.finish()?.sync_all()?;
    verify(file, prefix, files)
}

fn verify(file: &Path, prefix: &str, files: &Files) -> Result {
    let mut zip = ZipArchive::new(File::open(file)?)?;
    if zip.len() != files.len() {
        return Err("Unexpected ZIP entry count".into());
    }
    for (i, (name, expected)) in files.iter().enumerate() {
        let entry = zip.by_index(i)?;
        if entry.name()? != format!("{prefix}/{name}")
            || !entry.is_file()
            || entry.size() != expected.len() as u64
        {
            return Err(format!("Unexpected ZIP entry at {i}").into());
        }
        let mut bytes = Vec::new();
        entry
            .take(expected.len() as u64 + 1)
            .read_to_end(&mut bytes)?;
        if &bytes != expected {
            return Err(format!("ZIP content differs for {name}").into());
        }
    }
    Ok(())
}

fn revision(root: &Path) -> Result<String> {
    let git = |args: &[&str]| -> Result<String> {
        Ok(String::from_utf8(capture(hidden(
            Command::new("git").current_dir(root).args(args),
        ))?)?
        .trim()
        .to_owned())
    };
    let mut commit = git(&["rev-parse", "--verify", "HEAD"])?;
    if !git(&["status", "--porcelain"])?.is_empty() {
        commit.push_str("-dirty");
    }
    Ok(commit)
}

#[derive(Parser)]
#[command(name = "native.rs")]
struct Args {
    #[arg(value_parser = ["debug", "release"])]
    profile: String,
    #[arg(long)]
    cross_windows_gnu: bool,
}

fn execute() -> Result {
    let args = Args::parse();
    let profile = args.profile.as_str();
    let mode = if args.cross_windows_gnu {
        Build::Cross
    } else {
        Build::Native
    };
    let root = support::workspace_root(env!("CARGO_MANIFEST_PATH"))?;
    let target = support::target_directory(&root)?;
    if !native_target::local_build_dir(&root, &target) {
        return Err(
            "Set CARGO_TARGET_DIR to a build directory under this workspace's target".into(),
        );
    }
    let commit = revision(&root)?;
    let rust = String::from_utf8(capture(hidden(
        Command::new("rustc").args(["+stable", "--version"]),
    ))?)?;
    let packages = root.join("target").join(mode.packages());
    fs::create_dir_all(&packages)?;
    let dir = packages.join(format!(
        "{profile}-{}",
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    ));
    fs::create_dir(&dir)?;
    println!("Build records: {}", dir.display());
    let mut files = vec![
        ("exa.exe", build(&root, &target, &dir, profile, true, mode)?),
        (
            "exa-server.exe",
            build(&root, &target, &dir, profile, false, mode)?,
        ),
    ];
    for (name, source) in DOCS {
        let data = fs::read(root.join(source))?;
        if data.is_empty() {
            return Err(format!("Empty package input {source}").into());
        }
        files.push((name, data));
    }
    let host = String::from_utf8(capture(hidden(
        Command::new("rustc").args(["+stable", "-vV"]),
    ))?)?;
    let platform = match mode {
        Build::Cross => WINDOWS_GNU,
        Build::Native => host
            .lines()
            .find_map(|line| line.strip_prefix("host: "))
            .ok_or("Missing Rust target")?,
    };
    let notices = native_notices::build(&root, &dir, platform)?;
    files.push(("licenses/cargo-notices.txt", notices));
    if revision(&root)? != commit {
        return Err("Source revision changed while packaging".into());
    }
    let mut info = format!(
        "exa for Windows x86-64\nProfile: {profile}\nCommit: {commit}\nRust: {}\nCargo.lock SHA-256: {}\n",
        rust.trim(),
        sha(&fs::read(root.join("Cargo.lock"))?)
    );
    if mode == Build::Cross {
        info.push_str(&format!(
            "Cross target: {WINDOWS_GNU}\nWindows runtime validation pending\n"
        ));
    }
    files.push(("BUILD-INFO.txt", info.into_bytes()));
    let mut sums = String::new();
    for (name, data) in &files {
        sums.push_str(&format!("{}  {name}\n", sha(data)));
    }
    native_target::manifest(&sums).ok_or("Invalid package manifest")?;
    files.push(("SHA256SUMS.txt", sums.into_bytes()));
    let suffix = if mode == Build::Cross { "-gnu" } else { "" };
    let prefix = format!("exa-{profile}-windows-x86_64{suffix}");
    let name = format!("{prefix}.zip");
    let path = dir.join(&name);
    archive(&path, &prefix, &files)?;
    let sum = sha(&fs::read(&path)?);
    fs::write(dir.join("SHA256SUMS.txt"), format!("{sum}  {name}\n"))?;
    println!(
        "Verified {} entries in {}\nSHA-256 {sum}",
        files.len(),
        path.display()
    );
    Ok(())
}

fn main() {
    support::finish(execute());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn package_arguments() {
        assert!(
            !Args::try_parse_from(["native", "debug"])
                .unwrap()
                .cross_windows_gnu
        );
        assert!(
            Args::try_parse_from(["native", "release", "--cross-windows-gnu"])
                .unwrap()
                .cross_windows_gnu
        );
        assert!(Args::try_parse_from(["native", "profile"]).is_err());
        assert!(Args::try_parse_from(["native", "release", "--cross"]).is_err());
    }

    #[test]
    fn only_an_exact_production_receipt_is_accepted() {
        let root = Path::new("root");
        let target = root.join("target/cargo");
        let row = json!({"reason":"compiler-artifact","manifest_path":root.join("crates/desktop").join("Cargo.toml"),
            "executable":target.join("debug").join("exa.exe"),"target":{"kind":["bin"],"name":"exa"},
            "profile":{"test":false,"opt_level":"0","debug_assertions":true},"features":["desktop","default"]});
        let accept = |text: &str| {
            artifact(
                text.as_bytes(),
                root,
                &target,
                "crates/desktop",
                "exa",
                "debug",
            )
            .is_ok()
        };
        let end = json!({"reason":"build-finished","success":true});
        assert!(accept(&format!("{row}\n{end}")));
        assert!(!accept(&row.to_string()));
        assert!(!accept(&format!("{row}\n{row}\n{end}")));
        for (key, value) in [
            ("executable", json!("other.exe")),
            ("executable", json!(root.join("target/debug/exa.exe"))),
            ("features", json!(["desktop", "window-check"])),
            ("features", json!([])),
            ("manifest_path", json!("another")),
            ("target", json!({"name":"exa","kind":["test"]})),
        ] {
            let mut other = row.clone();
            other[key] = value;
            assert!(!accept(&format!("{other}\n{end}")));
        }
        let mut other = row.clone();
        other["profile"]["debug_assertions"] = json!(false);
        assert!(!accept(&format!("{other}\n{end}")));
    }

    #[test]
    fn cross_and_native_receipts_are_not_interchangeable() {
        let root = Path::new("root");
        let target = root.join("target/cargo");
        let native = Build::Native.output(&target);
        let cross = Build::Cross.output(&target);
        assert_ne!(Build::Native.packages(), Build::Cross.packages());
        assert_eq!(native, target);
        assert_eq!(cross, target.join("x86_64-pc-windows-gnu"));
        for output in [&native, &cross] {
            let row = json!({"reason":"compiler-artifact","manifest_path":root.join("crates/server").join("Cargo.toml"),
                "executable":output.join("release").join("exa-server.exe"),"target":{"kind":["bin"],"name":"exa-server"},
                "profile":{"test":false,"opt_level":"3","debug_assertions":false},"features":[]});
            let end = json!({"reason":"build-finished","success":true});
            let log = format!("{row}\n{end}");
            for expected in [&native, &cross] {
                assert_eq!(
                    artifact(
                        log.as_bytes(),
                        root,
                        expected,
                        "crates/server",
                        "exa-server",
                        "release"
                    )
                    .is_ok(),
                    output == expected
                );
            }
        }
    }

    #[test]
    fn reject_wrong_architecture_and_test_builds() {
        let mut data = vec![0; 128];
        data[..2].copy_from_slice(b"MZ");
        data[60] = 72;
        data[72..78].copy_from_slice(b"PE\0\0\x64\x86");
        assert!(check_binary(&data).is_ok());
        data[76] = 0;
        assert!(check_binary(&data).is_err());
        data[76] = 0x64;
        data.extend(b"focus-left-motion-W");
        assert!(check_binary(&data).is_err());
        assert!(check_binary(&data[..63]).is_err());
    }

    #[test]
    fn reject_extra_files_wrong_root_and_same_length_changes() -> Result {
        let root = support::workspace_root(env!("CARGO_MANIFEST_PATH"))?;
        let dir = root.join("target").join(format!(
            "package-test-{}",
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir_all(&dir)?;
        let path = dir.join("test.zip");
        let mut files = vec![("exa.exe", vec![1, 2]), ("licenses/source.md", vec![3])];
        archive(&path, "exa", &files)?;
        assert!(archive(&path, "exa", &files).is_err());
        assert!(verify(&path, "bad", &files).is_err());
        files[0].1[1] = 3;
        assert!(verify(&path, "exa", &files).is_err());
        files[0].1[1] = 2;
        files.push(("save/client.uuid", vec![0]));
        let extra = dir.join("extra.zip");
        archive(&extra, "exa", &files)?;
        files.pop();
        assert!(verify(&extra, "exa", &files).is_err());
        Ok(())
    }
}
