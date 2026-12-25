//! Copy one validated industrial flow checkpoint into an exclusive sandbox.
use super::super::{
    archive::{circuit, lock, pin, read, uuid},
    fixture::{hashes, Hashes},
};
use anyhow::{ensure, Context, Result};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

fn run_id(name: &str) -> Result<String> {
    let id = std::env::var(name)?;
    ensure!(uuid(id.as_bytes()), "Invalid sandbox run ID");
    Ok(id)
}

pub(super) struct Sandbox {
    pub root: PathBuf,
    pub save: PathBuf,
    source: PathBuf,
    original: Hashes,
    previous: [u8; 32],
    identity: Option<[u8; 32]>,
    _pins: Vec<File>,
}

impl Sandbox {
    pub fn claim() -> Result<Self> {
        let source_id = run_id("EXA_SANDBOX_SOURCE")?;
        let dest_id = run_id("EXA_SANDBOX_RUN")?;
        ensure!(source_id != dest_id, "A distinct run ID is required");
        let tree = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let target = tree.join("target");
        let base = target.join("industry-flow-quic");
        let source = base.join(&source_id);
        let mut pins = vec![pin(&target)?, pin(&base)?, pin(&source)?];
        let pointer = read(&target.join("industry-flow-fixture-path.txt"), 4096)?;
        let expected = tree
            .join("client/../target/industry-flow-quic")
            .join(&source_id)
            .join("world3d.bin");
        ensure!(
            std::str::from_utf8(&pointer)?.replace('\\', "/")
                == expected.to_string_lossy().replace('\\', "/"),
            "Stale flow fixture pointer"
        );
        let files = circuit(&source, true).context("Invalid flow source")?;
        let original = hashes(&files);
        let parent = target.join("r6-f3-validation");
        if !parent.try_exists()? {
            fs::create_dir(&parent)?;
        }
        pins.push(pin(&parent)?);
        let root = parent.join(dest_id);
        let save = root.join("play");
        for dir in [&root, &save] {
            fs::create_dir(dir)?;
            pins.push(pin(dir)?);
        }
        let folders: BTreeSet<_> = files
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
        ensure!(hashes(&circuit(&save, true)?) == original);
        let result = Self {
            root,
            save,
            source,
            previous: original["world3d.bin"].1,
            original,
            identity: None,
            _pins: pins,
        };
        result.unchanged()?;
        File::create_new(result.root.join("started"))?.sync_all()?;
        Ok(result)
    }

    pub fn unchanged(&self) -> Result<()> {
        ensure!(
            hashes(&circuit(&self.source, true)?) == self.original,
            "Original flow source changed"
        );
        Ok(())
    }

    pub fn stopped(&mut self) -> Result<()> {
        let _locks = (
            lock(&self.save.join("world3d.bin.lock"))?,
            lock(&self.save.join("1.uuid.lock"))?,
        );
        let current = hashes(&circuit(&self.save, false)?);
        let player = current["1.uuid"].1;
        ensure!(
            self.identity
                .replace(player)
                .is_none_or(|old| old == player),
            "Local identity changed"
        );
        ensure!(
            current["world3d.bin"].1 != self.previous,
            "Missing checkpoint"
        );
        self.previous = current["world3d.bin"].1;
        self.unchanged()
    }
}
