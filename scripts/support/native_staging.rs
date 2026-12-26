//! Staging fixtures for native package tests.
use crate::support::{Result, unique_directory};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

fn same_file_contents(a: &Path, b: &Path) -> io::Result<bool> {
    if !b.exists() || fs::metadata(a)?.len() != fs::metadata(b)?.len() {
        return Ok(false);
    }
    let mut a = fs::File::open(a)?;
    let mut b = fs::File::open(b)?;
    let (mut ab, mut bb) = ([0u8; 65536], [0u8; 65536]);
    loop {
        let n = a.read(&mut ab)?;
        if n == 0 {
            return Ok(true);
        }
        b.read_exact(&mut bb[..n])?;
        if ab[..n] != bb[..n] {
            return Ok(false);
        }
    }
}

fn copy_tree(source: &Path, dest: &Path) -> Result {
    for entry in walkdir::WalkDir::new(source)
        .follow_root_links(false)
        .follow_links(false)
    {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type().is_symlink() {
            return Err(format!("Refusing staging symlink: {}", path.display()).into());
        }
        let target = if entry.depth() == 0 {
            dest.to_owned()
        } else {
            dest.join(path.strip_prefix(source)?)
        };
        if entry.file_type().is_dir() {
            fs::create_dir_all(target)?;
        } else {
            fs::copy(path, target)?;
        }
    }
    Ok(())
}

#[test]
fn staged_copy_preserves_unicode_paths_and_comparison_detects_same_length_changes() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target/script-tests");
    let fixture = unique_directory(&root, "copy").unwrap();
    let source = fixture.join("源 目录");
    let dest = fixture.join("输出 目录");
    fs::create_dir_all(source.join("sub")).unwrap();
    fs::write(source.join("sub/a.bin"), b"test").unwrap();
    copy_tree(&source, &dest).unwrap();
    let a = source.join("sub/a.bin");
    let b = dest.join("sub/a.bin");
    assert!(same_file_contents(&a, &b).unwrap());
    fs::write(&b, b"next").unwrap();
    assert!(!same_file_contents(&a, &b).unwrap());
    assert_eq!(fs::read(&a).unwrap(), b"test");

    copy_tree(&a, &b).unwrap();
    assert!(same_file_contents(&a, &b).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let link = source.join("link");
        symlink("sub", &link).unwrap();
        assert!(copy_tree(&link, &dest).is_err());
        assert!(copy_tree(&source, &dest).is_err());
    }
}
