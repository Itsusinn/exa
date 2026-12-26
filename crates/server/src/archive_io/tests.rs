use super::*;
use std::fs;

const MAGIC: &[u8; 8] = b"DNGIND08";
const MAX: usize = 64 * 1024 * 1024;

fn directory() -> tempfile::TempDir {
    crate::test_dir("archive-io-tests")
}

fn open_error(path: &Path) -> String {
    MappedArchive::open(path, MAGIC).err().unwrap().to_string()
}

#[test]
fn current_archive_layout_alignment_and_exclusive_creation() {
    let dir = directory();
    let path = dir.path().join("archive");
    assert_eq!(open_error(&path), "open archive");
    for payload in [b"".as_slice(), &[0, 1, 128, 255]] {
        write_new(&path, MAGIC, payload).unwrap();
        let mut expected = MAGIC.to_vec();
        expected.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        expected.extend_from_slice(payload);
        assert!(write_new(&path, MAGIC, b"replacement").is_err());
        let error =
            create_and_write(&path, |_| panic!("existing archive reached writer")).unwrap_err();
        assert_eq!(
            error.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::AlreadyExists
        );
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
fn small_checkpoint_files_reopen_together_and_zeroed_files_are_rejected() {
    let dir = directory();
    let files =
        [(b"DNGREG01", 328), (b"DNGIND08", 304), (b"DNGFRT01", 228)].map(|(magic, length)| {
            let path = dir.path().join(format!("{length}.rkyv"));
            let payload: Vec<_> = (0..=255u8).cycle().take(length - HEADER).collect();
            write_new(&path, magic, &payload).unwrap();
            (path, magic, payload)
        });
    for (path, magic, payload) in files {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        check_direct_read(&path, magic, &payload);
        assert_eq!(
            MappedArchive::open(&path, magic).unwrap().payload(),
            payload
        );
        let zeros = vec![0; HEADER + payload.len()];
        fs::write(&path, &zeros).unwrap();
        let err = MappedArchive::open(&path, magic).err().unwrap();
        assert_eq!(err.to_string(), "invalid archive magic");
        assert_eq!(fs::read(&path).unwrap(), zeros);
    }
}

// A cached read succeeded even when the Linux NTFS driver returned zeros
// for a direct read of the same small checkpoint after mmap flush and fsync.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn check_direct_read(path: &Path, magic: &[u8; 8], payload: &[u8]) {
    use std::io::{ErrorKind, Read};
    use std::os::unix::fs::OpenOptionsExt;

    const O_DIRECT: i32 = 0o40000; // Linux x86-64
    #[repr(align(4096))]
    struct Block([u8; 4096]);

    let mut block = Block([0; 4096]);
    let read = File::options()
        .read(true)
        .custom_flags(O_DIRECT)
        .open(path)
        .and_then(|mut file| file.read(&mut block.0));
    let n = match read {
        Err(e) if matches!(e.kind(), ErrorKind::InvalidInput | ErrorKind::Unsupported) => {
            eprintln!("Direct I/O unavailable on test filesystem: {e}");
            return;
        }
        result => result.unwrap(),
    };
    assert_eq!(n, HEADER + payload.len());
    archive::decode(&block.0[..n], magic).unwrap();
    assert_eq!(&block.0[HEADER..n], payload);
}

#[test]
fn failed_writes_remove_only_the_new_file_and_allow_immediate_retry() {
    let dir = directory();
    let sentinel = dir.path().join("previous.rkyv");
    fs::write(&sentinel, b"keep").unwrap();
    for (name, prefix, message) in [
        ("empty.rkyv", b"".as_slice(), "failed after creation"),
        ("partial.rkyv", b"DNG", "failed after partial write"),
    ] {
        let path = dir.path().join(name);
        let error = create_and_write(&path, |mut file| {
            file.write_all(prefix)?;
            assert_eq!(file.metadata()?.len(), prefix.len() as u64);
            anyhow::bail!(message);
        })
        .unwrap_err();
        assert_eq!(error.to_string(), message);
        assert!(!path.try_exists().unwrap());
        assert_eq!(fs::read(&sentinel).unwrap(), b"keep");

        write_new(&path, MAGIC, b"retry").unwrap();
        let archive = MappedArchive::open(&path, MAGIC).unwrap();
        assert_eq!(archive.payload(), b"retry");
    }
}

#[cfg(windows)]
#[test]
fn cleanup_failure_preserves_the_write_error() {
    let dir = directory();
    let path = dir.path().join("busy.rkyv");
    // A duplicate of the exclusive handle denies deletion until we release it.
    let mut held = None;
    let error = create_and_write(&path, |file| {
        held = Some(file.try_clone()?);
        Err(std::io::Error::other("injected write error").into())
    })
    .unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().to_string(),
        "injected write error"
    );
    drop(held);
    fs::remove_file(&path).unwrap();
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
