//! Accept only a single-use initial save exported by utility_bridge_fixture in this worktree.
use std::fs;
use std::path::{Path, PathBuf};

use crate::plain;

fn check_tree(path: &Path) {
    if plain(path).is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            check_tree(&entry.unwrap().path());
        }
    } else {
        assert!(plain(path).is_file());
    }
}
pub fn claim(prefix: &str) -> (PathBuf, PathBuf) {
    crate::check_label(prefix);
    let id = std::env::var("EXA_UTILITY_FIXTURE").unwrap();
    assert_eq!(id.len(), 36);
    for (i, b) in id.bytes().enumerate() {
        assert!(match i {
            8 | 13 | 18 | 23 => b == b'-',
            14 => b == b'4',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
            _ => b.is_ascii_digit() || matches!(b, b'a'..=b'f'),
        });
    }
    let target = crate::target();
    assert!(plain(&target).is_dir());
    let mut root = target.clone();
    for name in ["r6-d2-validation", "quic", &id] {
        root.push(name);
        assert!(plain(&root).is_dir());
    }
    let host = target.join(format!("{prefix}-host-{id}"));
    assert_eq!(
        PathBuf::from(std::env::var_os("EXA_HOST_TEST_DIR").unwrap()),
        host
    );
    for name in ["started", "world.bin.lock", "alice.uuid.lock"] {
        assert!(!root.join(name).try_exists().unwrap());
    }
    check_tree(&root);
    assert_eq!(
        fs::read(root.join("utility-bridge.txt")).unwrap(),
        id.as_bytes()
    );
    for name in ["world.bin", "alice.uuid"] {
        let meta = plain(&root.join(name));
        assert!(meta.is_file() && meta.len() > 0);
    }
    fs::create_dir(&host).unwrap();
    fs::File::create_new(root.join("started")).unwrap();
    eprintln!("Locked single-use survival save {id}");
    (root, host)
}
pub fn released(root: &Path) {
    let _locks = ["world.bin.lock", "alice.uuid.lock"].map(|name| {
        let lock = fs::OpenOptions::new()
            .write(true)
            .open(root.join(name))
            .unwrap();
        lock.try_lock().unwrap();
        lock
    });
}
