//! Lock the stopped source read-only and copy only F1a save files. Record absolute paths for F1c.
use super::super::{
    archive::{inspect, lock, pin, plain, single, Files},
    fixture::{hashes, number, Hashes},
};
use anyhow::{ensure, Result};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    time::SystemTime,
};

const LOCKS: [&str; 2] = ["1.uuid.lock", "world3d.bin.lock"];

fn stopped(root: &Path) -> Result<([File; 2], Files)> {
    let player = lock(&root.join(LOCKS[0]));
    let world = lock(&root.join(LOCKS[1]));
    let locks = [player?, world?];
    let mut files = inspect(root, false)?;
    ensure!(files.len() == 11);
    for name in LOCKS {
        ensure!(files.insert(name.into(), Vec::new()).is_none());
    }
    Ok((locks, files))
}

type Times = BTreeMap<String, SystemTime>;

fn times(root: &Path, files: &Files) -> Result<Times> {
    files
        .keys()
        .map(|name| Ok((name.clone(), fs::metadata(root.join(name))?.modified()?)))
        .collect()
}

fn verify(original: &Hashes, dates: &Times, current: &Hashes, now: &Times) -> Result<()> {
    ensure!(
        original.len() == 13
            && original == current
            && dates == now
            && dates.keys().eq(original.keys())
    );
    Ok(())
}

pub(super) struct Copy {
    pub root: PathBuf,
    pub save: PathBuf,
    pub identity: String,
    source: PathBuf,
    original: Hashes,
    dates: Times,
    previous: [u8; 32],
    _held: Vec<File>,
}

impl Copy {
    pub fn claim() -> Result<Self> {
        let from = number("EXA_STATION_RUN")?;
        let to = number("EXA_UTILITY_RUN")?;
        ensure!(from != to);
        let target = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("target");
        let mut held = vec![pin(&target)?];
        let mut source = target.clone();
        let parts = [
            "m8j1-station".to_owned(),
            format!("run-{from}"),
            "survival".to_owned(),
        ];
        for part in parts {
            source.push(part);
            held.push(pin(&source)?);
        }
        let (locks, files) = stopped(&source)?;
        held.extend(locks);
        for name in files.keys() {
            if let Some((dir, _)) = name.split_once('/') {
                held.push(pin(&source.join(dir))?);
            }
            if !LOCKS.contains(&name.as_str()) {
                let file = plain(&source.join(name), false)?;
                single(&file)?;
                held.push(file);
            }
        }
        let dates = times(&source, &files)?;
        let original = hashes(&files);
        let base = target.join("r6-f1b-validation");
        if !base.try_exists()? {
            fs::create_dir(&base)?;
        }
        held.push(pin(&base)?);
        let root = base.join(format!("run-{to}"));
        let save = root.join("survival");
        let started = root.join("started");
        for dir in [&root, &save, &started] {
            fs::create_dir(dir)?;
            held.push(pin(dir)?);
        }
        let mut copy = Self {
            previous: original["world3d.bin"].1,
            identity: String::from_utf8(files["1.uuid"].clone())?,
            source,
            original,
            dates,
            root,
            save,
            _held: held,
        };
        copy.unchanged()?;
        let mut log = File::create_new(copy.root.join("copied.log"))?;
        single(&log)?;
        let folders: std::collections::BTreeSet<_> = files
            .keys()
            .filter_map(|name| name.split_once('/').map(|(dir, _)| dir))
            .collect();
        ensure!(folders.len() == 5);
        for folder in folders {
            let path = copy.save.join(folder);
            fs::create_dir(&path)?;
            copy._held.push(pin(&path)?);
        }
        for (name, bytes) in &files {
            let path = copy.save.join(name);
            write_new(&path, bytes)?;
            for byte in copy.original[name].1 {
                write!(log, "{byte:02x}")?;
            }
            writeln!(log, " {} {}", bytes.len(), path.display())?;
        }
        log.sync_all()?;
        let (_locks, actual) = stopped(&copy.save)?;
        ensure!(files == actual && hashes(&actual) == copy.original);
        copy.unchanged()?;
        write_new(&copy.root.join("verified.txt"), to.to_string().as_bytes())?;
        Ok(copy)
    }

    pub fn unchanged(&self) -> Result<()> {
        let mut files = inspect(&self.source, false)?;
        for name in LOCKS {
            let file = plain(&self.source.join(name), false)?;
            single(&file)?;
            ensure!(file.metadata()?.len() == 0);
            files.insert(name.into(), Vec::new());
        }
        verify(
            &self.original,
            &self.dates,
            &hashes(&files),
            &times(&self.source, &files)?,
        )
    }

    pub fn receipt(&self) -> Result<()> {
        let (_locks, files) = stopped(&self.save)?;
        let mut map = serde_json::Map::new();
        for (name, (_, digest)) in hashes(&files) {
            if LOCKS.contains(&name.as_str()) {
                continue;
            }
            let key = if name == "1.uuid" {
                "client.uuid".into()
            } else {
                name
            };
            use std::fmt::Write as _;
            let mut hex = String::with_capacity(64);
            for b in digest {
                write!(hex, "{b:02x}")?;
            }
            map.insert(key, hex.into());
        }
        let receipt = serde_json::json!({"profile":"cpu-station-v1","passed":true,"run":self.root.file_name().unwrap().to_str().unwrap(),"stages":super::record::ORDER.len(),"sha256":map});
        write_new(
            &self.root.join("operation.json"),
            &serde_json::to_vec(&receipt)?,
        )
    }

    pub fn stopped(&mut self) -> Result<()> {
        let (_locks, files) = stopped(&self.save)?;
        let current = hashes(&files);
        ensure!(current["1.uuid"] == self.original["1.uuid"]);
        ensure!(current["world3d.bin"].1 != self.previous);
        self.previous = current["world3d.bin"].1;
        self.unchanged()
    }
}

fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    let mut out = File::create_new(path)?;
    single(&out)?;
    out.write_all(data)?;
    out.sync_all()?;
    Ok(())
}

#[test]
fn changed_content_time_or_missing_lock_fails() -> Result<()> {
    let mut files: Files = (0..11).map(|i| (i.to_string(), vec![1])).collect();
    for name in LOCKS {
        files.insert(name.into(), Vec::new());
    }
    let dates: Times = files
        .keys()
        .map(|n| (n.clone(), SystemTime::UNIX_EPOCH))
        .collect();
    let original = hashes(&files);
    verify(&original, &dates, &original, &dates)?;
    let mut later = dates.clone();
    *later.get_mut("0").unwrap() += std::time::Duration::from_secs(1);
    ensure!(verify(&original, &dates, &original, &later).is_err());
    files.insert("0".into(), vec![2]);
    ensure!(verify(&original, &dates, &hashes(&files), &dates).is_err());
    files.insert("0".into(), vec![1]);
    files.remove(LOCKS[0]);
    ensure!(verify(&original, &dates, &hashes(&files), &dates).is_err());
    Ok(())
}
