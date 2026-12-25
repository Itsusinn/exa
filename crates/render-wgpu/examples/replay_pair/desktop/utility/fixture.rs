//! Derive the source from this tree. Validate before claiming it and preserve the marker on failure.
use super::*;
use archive::Phase::{Initial, Saved};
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

fn snapshot(root: &Path, token: &str, started: bool) -> Result<Files> {
    let mut names = BTreeSet::from([
        "alice.uuid".to_owned(),
        "world.bin".into(),
        "utility-bridge.txt".into(),
    ]);
    if started {
        names.insert("started".into());
        ensure!(read(&root.join("started"), 0)?.is_empty());
    }
    names.extend(archive::KINDS.map(|(k, _)| format!("world.{k}")));
    exact(root, names)?;
    ensure!(
        read(&root.join("utility-bridge.txt"), 36)? == token.as_bytes(),
        "bridge marker mismatch"
    );
    let identity = read(&root.join("alice.uuid"), 36)?;
    archive::canonical(&identity)?;
    let data = read(&root.join("world.bin"), (1 << 20) - 1)?;
    let manifest = archive::manifest(&data, Initial)?;
    let index = format!("{}.rkyv", manifest.generation);
    let mut files = Files::new();
    let mut left = 128_u64 << 20;
    for (kind, magic) in archive::KINDS {
        let dir = root.join(format!("world.{kind}"));
        let _pin = directory(&dir)?;
        let mut expected = BTreeSet::from([index.clone()]);
        if kind == "chunks" {
            expected.extend(manifest.regions.iter().cloned());
        }
        exact(&dir, expected.clone())?;
        for name in expected {
            let bytes = read(&dir.join(&name), left.min(32 << 20))?;
            left -= bytes.len() as u64;
            let header = if name == index { magic } else { b"DNGCHK01" };
            let body = archive::payload(&bytes, header)?;
            // The filename binds the player generation. The payload contains only version and players.
            if !matches!(kind, "players" | "chunks") {
                ensure!(
                    body.windows(36)
                        .any(|w| w == manifest.generation.as_bytes()),
                    "sidecar generation mismatch"
                );
            }
            match kind {
                "chunks" if name == index => {
                    let refs = super::disk::regions(body, manifest.generation, Initial)?;
                    ensure!(
                        refs.keys().eq(manifest.regions.iter()),
                        "initial region index references another generation"
                    );
                }
                "chunks" => super::disk::chunk(body, manifest.generation)?,
                "players" => archive::player(body, &identity)?,
                "industry" => archive::devices(body)?,
                _ => {}
            }
            files.insert(PathBuf::from(format!("world3d.{kind}")).join(name), bytes);
        }
    }
    files.insert("world3d.bin".into(), data);
    files.insert("client.uuid".into(), identity);
    Ok(files)
}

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

pub(in super::super) struct Origin {
    root: PathBuf,
    token: String,
    digests: BTreeMap<PathBuf, String>,
}

fn digests(files: &Files) -> BTreeMap<PathBuf, String> {
    files.iter().map(|(p, b)| (p.clone(), sha256(b))).collect()
}

pub(in super::super) fn pin(path: &Path) -> Result<Vec<File>> {
    path.ancestors()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(directory)
        .collect()
}

impl Origin {
    pub(super) fn verify(&self, dir: &Path) -> Result<Value> {
        let id = self.token.replace('-', "");
        ensure!(source(&id, dir)? == (self.root.clone(), self.token.clone()));
        let _source = pin(&self.root)?;
        let _user = pin(&dir.join("user"))?;
        let files = snapshot(&self.root, &self.token, true)?;
        ensure!(digests(&files) == self.digests, "original changed");
        let identity = read(&dir.join("user/client.uuid"), 36)?;
        ensure!(
            identity == files[Path::new("client.uuid")],
            "identity changed on reopen"
        );
        let data = read(&dir.join("user/world3d.bin"), (1 << 20) - 1)?;
        let current = archive::manifest(&data, Saved)?;
        ensure!(
            current.generation
                != archive::manifest(&files[Path::new("world3d.bin")], Initial)?.generation,
            "initial manifest generation remains after shutdown"
        );
        let mut hashes = json!({"world3d.bin":sha256(&data)});
        for (kind, magic) in archive::KINDS {
            let path = dir.join("user").join(format!("world3d.{kind}"));
            let _pin = directory(&path)?;
            let bytes = read(&path.join(format!("{}.rkyv", current.generation)), 32 << 20)?;
            let body = archive::payload(&bytes, magic)?;
            hashes[kind] = json!(sha256(&bytes));
            let mut expected = BTreeSet::from([format!("{}.rkyv", current.generation)]);
            if kind == "chunks" {
                for (name, key) in super::disk::regions(body, current.generation, Saved)? {
                    let part = read(&path.join(&name), 32 << 20)?;
                    let raw = archive::payload(&part, b"DNGCHK01")?;
                    super::disk::chunk(raw, key)?;
                    hashes["regions"][&name] = json!(sha256(&part));
                    expected.insert(name);
                }
            }
            exact(&path, expected)?;
            if kind == "players" {
                archive::player(body, &identity)?;
            } else if kind != "chunks" {
                ensure!(body.windows(36).any(|w| w == current.generation.as_bytes()));
            }
            if kind == "industry" {
                archive::devices(body)?;
            }
        }
        Ok(
            json!({"version":29,"manifest_bytes":data.len(),"identity_same":true,
            "archive_headers":5,"regions":4,"sha256":hashes,"independent_decode":false}),
        )
    }
}

pub(super) fn source(id: &str, dir: &Path) -> Result<(PathBuf, String)> {
    let token = archive::uuid(id)?;
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .context("project root")?
        .join("target");
    ensure!(dir.as_os_str() == target.join(format!("r10-native-{id}")).as_os_str());
    let root = target.join("r6-d2-validation/quic").join(&token);
    Ok((root, token))
}

#[cfg(test)]
pub(super) fn reopen(id: &str, dir: &Path) -> Result<Origin> {
    let (root, token) = source(id, dir)?;
    let _source = pin(&root)?;
    let digests = digests(&snapshot(&root, &token, true)?);
    Ok(Origin {
        root,
        token,
        digests,
    })
}

// The caller has exclusively created the empty run and user directories. Reject other paths.
pub(in super::super) fn claim(id: &str, dir: &Path) -> Result<Origin> {
    let (root, token) = source(id, dir)?;
    let _source = pin(&root)?;
    let user = dir.join("user");
    let _user = pin(&user)?;
    exact(dir, BTreeSet::from(["user".into()]))?;
    exact(&user, BTreeSet::new())?;
    let files = snapshot(&root, &token, false)?;
    create(&root.join("started"), &[])?;
    ensure!(
        snapshot(&root, &token, true)? == files,
        "fixture changed while claiming it"
    );
    copy(&user, &files)?;
    Ok(Origin {
        root,
        token,
        digests: digests(&files),
    })
}

#[test]
fn rejects_existing_markers_extra_files_and_hard_links() -> Result<()> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    let _pin = pin(&target)?;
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
