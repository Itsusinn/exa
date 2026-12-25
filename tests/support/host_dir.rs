//! Retained evidence for host and UI tests. Online callers can require an explicit root.
use std::{
    fs,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn create(label: &str, require_root: bool) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .join("target");
    let root = match std::env::var_os("EXA_HOST_TEST_DIR") {
        Some(path) => PathBuf::from(path),
        None if require_root => panic!("set EXA_HOST_TEST_DIR to a dedicated loopback directory"),
        None => target.clone(),
    };
    let relative = root
        .strip_prefix(&target)
        .expect("host tests must stay inside target");
    fs::create_dir_all(&target).unwrap();
    let mut parent = target;
    for component in relative.components() {
        assert!(matches!(component, Component::Normal(_)));
        parent.push(component);
        if let Err(error) = fs::create_dir(&parent) {
            assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
            assert!(parent.symlink_metadata().unwrap().is_dir());
        }
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = parent.join(format!("{label}-{}-{stamp}-{id}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    eprintln!("isolated test directory {dir:?}");
    dir
}
