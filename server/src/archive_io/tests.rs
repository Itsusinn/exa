use super::*;
use std::fs;

const MAGIC: &[u8; 8] = b"DNGIND07";
const MAX: usize = 64 * 1024 * 1024;

fn directory() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/archive-io-tests");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn open_error(path: &Path) -> String {
    MappedArchive::open(path, MAGIC).err().unwrap().to_string()
}

#[test]
fn legacy_layout_alignment_and_exclusive_creation() {
    let dir = directory();
    let path = dir.path().join("archive");
    assert_eq!(open_error(&path), "open archive");
    for payload in [b"".as_slice(), &[0, 1, 128, 255]] {
        write_new(&path, MAGIC, payload).unwrap();
        let mut expected = MAGIC.to_vec();
        expected.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        expected.extend_from_slice(payload);
        assert!(write_new(&path, MAGIC, b"replacement").is_err());
        assert_eq!(fs::read(&path).unwrap(), expected);
        let archive = MappedArchive::open(&path, MAGIC).unwrap();
        assert_eq!(archive.payload().as_ptr().align_offset(16), 0);
        #[cfg(windows)]
        {
            assert!(OpenOptions::new().write(true).open(&path).is_err());
            assert!(fs::remove_file(&path).is_err());
        }
        assert_eq!(archive.payload(), payload);
        drop(archive);
        fs::remove_file(&path).unwrap();
    }
}

#[test]
fn whole_file_limit_and_oversized_write_protection() {
    let dir = directory();
    let path = dir.path().join("archive");
    let mut bytes = vec![0u8; MAX - 15];
    bytes[0] = 1;
    bytes[MAX - 17] = 255;
    let reject = || {
        assert_eq!(
            write_new(&path, MAGIC, &bytes).unwrap_err().to_string(),
            "archive too large"
        );
    };
    reject();
    assert!(!path.exists());
    let payload = &bytes[..MAX - 16];
    write_new(&path, MAGIC, payload).unwrap();
    reject();
    assert_eq!(path.metadata().unwrap().len(), MAX as u64);
    let archive = MappedArchive::open(&path, MAGIC).unwrap();
    assert_eq!(archive.payload(), payload);
    drop(archive);
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(MAX as u64 + 1)
        .unwrap();
    assert_eq!(open_error(&path), "invalid archive length");
}

#[test]
fn malformed_archives_remain_intact() {
    let dir = directory();
    let path = dir.path().join("bad");
    let check = |bytes: &[u8], error: &str| {
        fs::write(&path, bytes).unwrap();
        assert_eq!(open_error(&path), error);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    };
    for end in 0..16 {
        check(&[0; 16][..end], "invalid archive length");
    }
    check(&[255; 16], "invalid archive magic");
    for declared in [0u64, 2, u64::MAX] {
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&declared.to_le_bytes());
        bytes.push(1);
        check(&bytes, "truncated archive");
    }
}
