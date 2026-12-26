//! Shared native test setup. Only use this crate as a dev-dependency.
use std::{
    fs,
    path::{Path, PathBuf},
};

pub mod host_dir;
pub mod local_pair;
pub mod utility;

fn check_label(label: &str) {
    assert!(
        !label.is_empty()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "invalid test directory label"
    );
}

fn target() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .join("target")
}

fn plain(path: &Path) -> fs::Metadata {
    let meta = fs::symlink_metadata(path).unwrap();
    assert!(!meta.is_symlink());
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        assert_eq!(meta.file_attributes() & 0x400, 0, "Reparse point rejected");
    }
    meta
}
