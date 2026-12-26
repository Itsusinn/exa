//! Accept only this worktree's fresh F0. Keep failed runs and require a new number each time.
use super::archive::{inspect, lock, pin, Files};
use anyhow::{ensure, Result};
use ring::digest::{digest, SHA256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

pub(super) type Hashes = BTreeMap<String, (usize, [u8; 32])>;

pub(super) fn hashes(files: &Files) -> Hashes {
    files
        .iter()
        .map(|(name, bytes)| {
            let hash = digest(&SHA256, bytes).as_ref().try_into().unwrap();
            (name.clone(), (bytes.len(), hash))
        })
        .collect()
}

pub(super) fn number(key: &str) -> Result<i64> {
    parse(&std::env::var(key)?)
}

fn parse(raw: &str) -> Result<i64> {
    let n = raw.parse::<i64>()?;
    ensure!(n > 0 && raw == n.to_string());
    Ok(n)
}

pub(super) struct Fixture {
    pub root: PathBuf,
    pub save: PathBuf,
    source: PathBuf,
    original: Hashes,
    previous: [u8; 32],
    _pins: Vec<File>,
}

impl Fixture {
    pub fn claim() -> Result<Self> {
        let from = number("EXA_UTILITY_RUN")?;
        let to = number("EXA_STATION_RUN")?;
        ensure!(from != to);
        Self::copy_run("r6-f0-validation", from, "m8j1-station", to)
    }

    pub(super) fn shelter() -> Result<Self> {
        let id = number("EXA_SHELTER_RUN")?;
        Self::copy_run("m9q-source", id, "m9q-world", id)
    }

    fn copy_run(input: &str, from: i64, output: &str, to: i64) -> Result<Self> {
        let target = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("target");
        let mut pins = vec![pin(&target)?];
        let mut source = target.clone();
        for part in [input, &format!("run-{from}"), "survival"] {
            source.push(part);
            pins.push(pin(&source)?);
        }
        let files = inspect(&source, true)?;
        let original = hashes(&files);
        let base = target.join(output);
        if !base.try_exists()? {
            fs::create_dir(&base)?;
        }
        pins.push(pin(&base)?);
        let root = base.join(format!("run-{to}"));
        let save = root.join("survival");
        for dir in [&root, &save] {
            fs::create_dir(dir)?;
            pins.push(pin(dir)?);
        }
        let folders: std::collections::BTreeSet<_> = files
            .keys()
            .filter_map(|name| name.split_once('/').map(|(dir, _)| dir))
            .collect();
        for folder in folders {
            let dir = save.join(folder);
            fs::create_dir(&dir)?;
            pins.push(pin(&dir)?);
        }
        for (name, data) in &files {
            let mut out = File::create_new(save.join(name))?;
            out.write_all(data)?;
            out.sync_all()?;
        }
        ensure!(hashes(&inspect(&save, true)?) == original);
        ensure!(hashes(&inspect(&source, true)?) == original);
        Ok(Self {
            previous: original["world3d.bin"].1,
            original,
            root,
            save,
            source,
            _pins: pins,
        })
    }

    pub fn unchanged(&self) -> Result<()> {
        ensure!(hashes(&inspect(&self.source, true)?) == self.original);
        Ok(())
    }

    pub fn stopped(&mut self) -> Result<()> {
        let world = lock(&self.save.join("world3d.bin.lock"));
        let player = lock(&self.save.join("1.uuid.lock"));
        let _locks = (world?, player?);
        let saved = hashes(&inspect(&self.save, false)?);
        ensure!(saved["1.uuid"] == self.original["1.uuid"]);
        ensure!(saved["world3d.bin"].1 != self.previous);
        self.previous = saved["world3d.bin"].1;
        self.unchanged()
    }
}

#[test]
fn only_canonical_run_numbers() {
    assert_eq!(parse("123").unwrap(), 123);
    for bad in [
        "",
        "0",
        "-1",
        "+1",
        "01",
        " 1",
        "1/2",
        "..",
        "9223372036854775808",
    ] {
        assert!(parse(bad).is_err());
    }
}
