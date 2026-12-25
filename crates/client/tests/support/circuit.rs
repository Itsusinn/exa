//! Shared test-only paths and offline guards for native industrial circuits.
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn directory(variable: &str, name: &str) -> PathBuf {
    let value = std::env::var(variable).unwrap();
    let id = value.parse::<i64>().unwrap();
    assert!(id > 0 && id.to_string() == value);
    let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    assert!(target.symlink_metadata().unwrap().is_dir());
    target.join(format!("r10-{name}-{id}"))
}

pub fn stopped(dir: &Path) -> [fs::File; 2] {
    let locks = lock_files(dir, ["world3d.bin.lock", "operator.uuid.lock"]);
    let identity = fs::read_to_string(dir.join("live/operator.uuid")).unwrap();
    assert!(!uuid::Uuid::parse_str(identity.trim()).unwrap().is_nil());
    locks
}

pub fn lock_files<const N: usize>(dir: &Path, names: [&str; N]) -> [fs::File; N] {
    for p in [dir, &dir.join("source"), &dir.join("live")] {
        assert!(p.symlink_metadata().unwrap().is_dir());
    }
    assert!(dir.join("reopened").symlink_metadata().unwrap().is_file());
    names.map(|name| {
        let f = fs::File::open(dir.join("live").join(name)).unwrap();
        assert_eq!(f.metadata().unwrap().len(), 0);
        f.try_lock().unwrap();
        f
    })
}

pub fn revisions(dir: &Path, [master, first, second]: [u64; 3]) {
    assert_eq!(
        fs::read_to_string(dir.join("reopened")).unwrap(),
        format!("{master} {first} {second}\n")
    );
}
