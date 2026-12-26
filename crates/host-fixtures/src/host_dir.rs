//! Retained evidence for host and UI tests. Online callers can require an explicit root.
use std::{
    fs,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn create(label: &str, require_root: bool) -> PathBuf {
    let target = crate::target();
    let root = match std::env::var_os("EXA_HOST_TEST_DIR") {
        Some(path) => PathBuf::from(path),
        None if require_root => panic!("set EXA_HOST_TEST_DIR to a dedicated loopback directory"),
        None => target.clone(),
    };
    create_in(&target, &root, label)
}

fn create_in(target: &Path, root: &Path, label: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    crate::check_label(label);
    let relative = root
        .strip_prefix(target)
        .expect("host tests must stay inside target");
    fs::create_dir_all(target).unwrap();
    assert!(crate::plain(target).is_dir());
    let mut parent = target.to_owned();
    for component in relative.components() {
        assert!(matches!(component, Component::Normal(_)));
        parent.push(component);
        if let Err(error) = fs::create_dir(&parent) {
            assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
            assert!(crate::plain(&parent).is_dir());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_runs_keep_distinct_directories_under_the_same_root() {
        let target = crate::target();
        let root = target.join("host-fixtures").join("shared");
        let first = std::thread::spawn(|| {
            let target = crate::target();
            create_in(&target, &target.join("host-fixtures/shared"), "pair")
        });
        let second = create_in(&target, &root, "pair");
        let first = first.join().unwrap();
        assert_ne!(first, second);
        for path in [first, second] {
            assert_eq!(path.parent(), Some(root.as_path()));
            fs::remove_dir(path).unwrap();
        }
    }

    #[test]
    fn root_and_label_cannot_escape_the_workspace_target() {
        let target = crate::target();
        for (root, label) in [
            (target.parent().unwrap().to_owned(), "pair"),
            (target.join(".."), "pair"),
            (target.clone(), "../pair"),
            (target.clone(), "/pair"),
        ] {
            assert!(std::panic::catch_unwind(|| create_in(&target, &root, label)).is_err());
        }
    }
}
