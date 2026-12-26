use anyhow::{ensure, Result};
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
};

fn lower(b: u8) -> bool {
    matches!(b, b'0'..=b'9' | b'a'..=b'f')
}

pub(crate) fn uuid(bytes: &[u8]) -> bool {
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, &b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            14 => b == b'4',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
            _ => lower(b),
        })
}
// Inspect open handles and retain directory handles through validation to prevent replacement.
pub(crate) fn plain(path: &Path, dir: bool) -> Result<File> {
    open_plain(path, dir, false)
}

pub(super) fn open_plain(path: &Path, dir: bool, _writer_open: bool) -> Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const NO_FOLLOW: u32 = 0x0020_0000;
        const BACKUP_SEMANTICS: u32 = 0x0200_0000;
        if dir {
            options
                .access_mode(0x80)
                .share_mode(3)
                .custom_flags(NO_FOLLOW | BACKUP_SEMANTICS);
        } else {
            options
                .share_mode(if _writer_open { 3 } else { 1 })
                .custom_flags(NO_FOLLOW);
        }
    }
    ensure!(!fs::symlink_metadata(path)?.is_symlink());
    let file = options.open(path)?;
    let m = file.metadata()?;
    ensure!(if dir { m.is_dir() } else { m.is_file() });
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(m.file_attributes() & 0x400 == 0);
    }
    Ok(file)
}

#[cfg(windows)]
pub(crate) fn single(file: &File) -> Result<()> {
    use std::os::windows::io::{AsRawHandle, RawHandle};
    #[repr(C)]
    #[derive(Default)]
    struct Standard {
        allocation: i64,
        end: i64,
        links: u32,
        delete: u8,
        directory: u8,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            file: RawHandle,
            class: i32,
            buffer: *mut Standard,
            len: u32,
        ) -> i32;
    }
    let mut info = Standard::default();
    // SAFETY: FileStandardInfo receives a live handle and a sufficiently large writable buffer.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            1,
            &mut info,
            size_of::<Standard>() as u32,
        )
    };
    ensure!(ok != 0 && info.links == 1 && info.delete == 0 && info.directory == 0);
    Ok(())
}

#[cfg(unix)]
pub(crate) fn single(file: &File) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    ensure!(file.metadata()?.nlink() == 1);
    Ok(())
}

pub(crate) fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let f = plain(path, false)?;
    single(&f)?;
    let n = f.metadata()?.len();
    ensure!(n <= limit);
    let mut data = Vec::new();
    f.take(n + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 == n);
    Ok(data)
}

#[test]
fn fixture_reads_require_one_regular_file_within_budget() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!(
            "fixture-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
    fs::create_dir(&root)?;
    let path = root.join("identity");
    let id = b"11111111-1111-4111-8111-111111111111";
    fs::write(&path, id)?;
    assert!(uuid(&read(&path, 36)?));
    assert!(!uuid(b"11111111-1111-4111-7111-111111111111"));
    assert!(read(&path, 35).is_err());
    assert!(plain(&root, false).is_err());
    assert!(plain(&path, true).is_err());
    let alias = root.join("alias");
    fs::hard_link(&path, &alias)?;
    assert!(read(&path, 36).is_err());
    fs::remove_file(&alias)?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&path, &alias)?;
        assert!(read(&alias, 36).is_err());
        fs::remove_file(&alias)?;
    }
    fs::remove_file(path)?;
    fs::remove_dir(root)?;
    Ok(())
}
