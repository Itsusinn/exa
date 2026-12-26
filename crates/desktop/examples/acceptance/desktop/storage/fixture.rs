use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Read, Write},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::PathBuf,
};

// Use FILE_FLAG_OPEN_REPARSE_POINT and add FILE_FLAG_BACKUP_SEMANTICS for directories.
const NO_FOLLOW: u32 = 0x0020_0000;
const DIRECTORY: u32 = 0x0200_0000;

pub(in super::super) fn directory(path: &Path) -> Result<File> {
    let file = File::options()
        .access_mode(0x80)
        .share_mode(3)
        .custom_flags(NO_FOLLOW | DIRECTORY)
        .open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_dir() && meta.file_attributes() & 0x400 == 0,
        "invalid directory"
    );
    Ok(file)
}

// Stable MetadataExt lacks the Windows link count. Query FileStandardInfo on the actual handle.
pub(super) fn single(file: &File) -> Result<u64> {
    #[repr(C)]
    #[derive(Default)]
    struct Standard {
        allocated: i64,
        end: i64,
        links: u32,
        deleting: u8,
        directory: u8,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            file: std::os::windows::io::RawHandle,
            class: i32,
            buffer: *mut Standard,
            len: u32,
        ) -> i32;
    }
    let meta = file.metadata()?;
    ensure!(meta.is_file() && meta.file_attributes() & 0x400 == 0);
    let mut info = Standard::default();
    // SAFETY: The handle remains valid and the output buffer matches FILE_STANDARD_INFO.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            1,
            &mut info,
            size_of::<Standard>() as u32,
        )
    };
    ensure!(
        ok != 0 && info.links == 1 && info.deleting == 0,
        "unexpected file link"
    );
    Ok(meta.len())
}

pub(in super::super) fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut file = File::options()
        .read(true)
        .share_mode(1)
        .custom_flags(NO_FOLLOW)
        .open(path)?;
    let len = single(&file)?;
    ensure!(len <= limit, "file too large");
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == len && single(&file)? == len);
    Ok(bytes)
}

pub(in super::super) fn create(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(NO_FOLLOW)
        .open(path)?;
    ensure!(single(&file)? == 0);
    file.write_all(bytes)?;
    file.sync_all()?;
    ensure!(single(&file)? == bytes.len() as u64);
    Ok(())
}

pub(in super::super) fn exact(dir: &Path, mut expected: BTreeSet<String>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        ensure!(
            entry?
                .file_name()
                .to_str()
                .is_some_and(|n| expected.remove(n)),
            "fixture contains a stale lock, marker or extra file"
        );
    }
    ensure!(expected.is_empty(), "incomplete fixture");
    Ok(())
}

type Files = BTreeMap<PathBuf, Vec<u8>>;

pub(in super::super) fn copy(user: &Path, files: &Files) -> Result<()> {
    exact(user, BTreeSet::new())?;
    let mut pins = Vec::new();
    let mut names = BTreeSet::from(["world3d.bin".to_owned(), "client.uuid".into()]);
    for (kind, _) in archive::KINDS {
        let name = format!("world3d.{kind}");
        let path = user.join(&name);
        fs::create_dir(&path)?;
        pins.push(directory(&path)?);
        names.insert(name);
    }
    for (rel, bytes) in files {
        let dest = user.join(rel);
        create(&dest, bytes)?;
        ensure!(
            read(&dest, bytes.len() as u64)? == *bytes,
            "copied bytes differ"
        );
    }
    exact(user, names)?;
    for (kind, _) in archive::KINDS {
        let name = format!("world3d.{kind}");
        let expected = files
            .keys()
            .filter_map(|p| p.strip_prefix(&name).ok())
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        exact(&user.join(name), expected)?;
    }
    Ok(())
}

pub(in super::super) fn pin(path: &Path) -> Result<Vec<File>> {
    path.ancestors()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(directory)
        .collect()
}

#[test]
fn rejects_existing_markers_extra_files_and_hard_links() -> Result<()> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    let name = super::super::native::random_name()?;
    let root = target.join(format!("m8i3b-files-{name}"));
    fs::create_dir(&root)?;
    let _dir = directory(&root)?;
    let marker = root.join("started");
    let user = root.join("user");
    fs::create_dir(&user)?;
    let mut files = Files::from([
        ("world3d.bin".into(), b"test-only".to_vec()),
        ("client.uuid".into(), b"test-only".to_vec()),
    ]);
    for (name, _) in archive::KINDS {
        files.insert(
            PathBuf::from(format!("world3d.{name}")).join("sample.rkyv"),
            vec![1, 2, 3],
        );
    }
    copy(&user, &files)?;
    assert!(copy(&user, &files).is_err());
    for (name, bytes) in &files {
        ensure!(read(&user.join(name), 10)? == *bytes, "copy overwritten");
    }
    create(&marker, &[])?;
    assert!(create(&marker, b"replacement").is_err());
    assert!(read(&marker, 0)?.is_empty());
    let names = BTreeSet::from(["started".to_owned(), "user".to_owned()]);
    exact(&root, names.clone())?;
    let lock = root.join("world.bin.lock");
    create(&lock, b"occupied")?;
    assert!(exact(&root, names).is_err());
    assert!(read(&lock, 7).is_err());
    let alias = root.join("alias");
    fs::hard_link(&lock, &alias)?;
    assert!(read(&alias, 8).is_err() && read(&lock, 8).is_err());
    Ok(())
}
