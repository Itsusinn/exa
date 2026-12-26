//! Save format boundary. Check the first manifest field before decoding its payload.
use super::regions;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub(super) fn world<'de, D: serde::Deserializer<'de>>(reader: D) -> Result<u32, D::Error> {
    let version = u32::deserialize(reader)?;
    if version != regions::WORLD_VERSION {
        return Err(serde::de::Error::custom(format_args!(
            "unsupported 3D save version {version}, expected {}",
            regions::WORLD_VERSION
        )));
    }
    Ok(version)
}

/// Preserve a fully validated pre-upgrade checkpoint before a future format migration.
#[allow(dead_code)]
pub(super) fn backup_version(path: &Path, bytes: &[u8], version: u32) -> Result<()> {
    'candidate: for suffix in 0..1000 {
        let backup = path.with_extension(if suffix == 0 {
            format!("v{version}.bak")
        } else {
            format!("v{version}.{suffix}.bak")
        });
        if let Some(meta) = metadata(&backup)? {
            if meta.is_file()
                && meta.len() == bytes.len() as u64
                && fs::read(&backup)? == bytes
                && archive_backup_complete(path, &backup)?
            {
                return Ok(());
            }
            continue;
        }
        // A reserved directory without a manifest still owns this suffix.
        for (_, destination) in directories(path, &backup) {
            if metadata(&destination)?.is_some() {
                continue 'candidate;
            }
        }
        let mut manifest = match File::create_new(&backup) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).context("create old world backup"),
        };
        for (source, destination) in directories(path, &backup) {
            let Some(files) = archive_files(&source)? else {
                continue;
            };
            fs::create_dir(&destination)?;
            for entry in files {
                let entry = entry?;
                anyhow::ensure!(
                    entry.file_type()?.is_file(),
                    "unexpected archive directory entry"
                );
                let mut original = File::open(entry.path())?;
                let mut copy = File::create_new(destination.join(entry.file_name()))?;
                io::copy(&mut original, &mut copy)?;
                copy.sync_all()?;
            }
        }
        manifest
            .write_all(bytes)
            .context("back up old world before migration")?;
        manifest.sync_all()?;
        return Ok(());
    }
    anyhow::bail!("no free world backup filename")
}

fn directories<'a>(
    path: &'a Path,
    backup: &'a Path,
) -> impl Iterator<Item = (PathBuf, PathBuf)> + 'a {
    regions::archive_directories().map(move |ext| {
        (
            path.with_extension(ext),
            backup.with_extension(format!("bak.{ext}")),
        )
    })
}

fn metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn archive_files(path: &Path) -> Result<Option<fs::ReadDir>> {
    let Some(meta) = metadata(path)? else {
        return Ok(None);
    };
    anyhow::ensure!(meta.is_dir(), "unexpected archive directory type");
    Ok(Some(fs::read_dir(path)?))
}

fn archive_backup_complete(path: &Path, backup: &Path) -> Result<bool> {
    for (source, destination) in directories(path, backup) {
        let Some(files) = archive_files(&source)? else {
            continue;
        };
        if !metadata(&destination)?.is_some_and(|m| m.is_dir()) {
            return Ok(false);
        }
        for entry in files {
            let entry = entry?;
            anyhow::ensure!(
                entry.file_type()?.is_file(),
                "unexpected archive directory entry"
            );
            let copy = destination.join(entry.file_name());
            let size = entry.metadata()?.len();
            if !metadata(&copy)?.is_some_and(|m| m.is_file() && m.len() == size)
                || !same_contents(File::open(entry.path())?, File::open(copy)?)?
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn same_contents(mut source: File, mut copy: File) -> io::Result<bool> {
    // Region archives can be large. Compare bounded slices while the world is locked.
    let mut left = [0; 16 * 1024];
    let mut right = [0; 16 * 1024];
    loop {
        let n = source.read(&mut left)?;
        if n == 0 {
            return Ok(copy.read(&mut right)? == 0);
        }
        copy.read_exact(&mut right[..n])?;
        if left[..n] != right[..n] {
            return Ok(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_empty_directory_and_reserved_sidecars_cannot_claim_a_complete_backup() {
        let dir = crate::test_dir("backup-tests");
        let path = dir.path().join("world3d.bin");
        let manifest = b"manifest-v28";
        std::fs::write(&path, manifest).unwrap();
        std::fs::create_dir(path.with_extension("players")).unwrap();
        let first = path.with_extension("v28.bak");
        std::fs::write(&first, manifest).unwrap();
        let reserved = path.with_extension("v28.1.bak.players");
        std::fs::create_dir(&reserved).unwrap();
        std::fs::write(reserved.join("reserved"), b"keep").unwrap();
        assert!(!archive_backup_complete(&path, &first).unwrap());
        backup_version(&path, manifest, 28).unwrap();
        assert!(!path.with_extension("v28.1.bak").exists());
        assert_eq!(std::fs::read(reserved.join("reserved")).unwrap(), b"keep");
        let second = path.with_extension("v28.2.bak");
        assert!(archive_backup_complete(&path, &second).unwrap());
        assert_eq!(std::fs::read(second).unwrap(), manifest);
    }

    #[test]
    fn equally_sized_files_must_match_through_the_last_byte() {
        let dir = crate::test_dir("backup-tests");
        let path = dir.path().join("world3d.bin");
        let manifest = b"manifest-v28";
        std::fs::write(&path, manifest).unwrap();
        let source = path.with_extension("chunks");
        std::fs::create_dir(&source).unwrap();
        let bytes = vec![9; 131_073];
        std::fs::write(source.join("region.rkyv"), &bytes).unwrap();
        backup_version(&path, manifest, 28).unwrap();
        let backup = path.with_extension("v28.bak");
        assert!(archive_backup_complete(&path, &backup).unwrap());
        let copy = backup.with_extension("bak.chunks").join("region.rkyv");
        let mut changed = bytes.clone();
        *changed.last_mut().unwrap() = 0;
        std::fs::write(&copy, &changed).unwrap();
        assert!(!archive_backup_complete(&path, &backup).unwrap());
        backup_version(&path, manifest, 28).unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), changed);
        assert_eq!(
            std::fs::read(path.with_extension("v28.1.bak.chunks").join("region.rkyv")).unwrap(),
            bytes
        );
    }

    #[test]
    fn archive_backup_is_complete_idempotent_and_preserves_reserved_copies() {
        let dir = crate::test_dir("backup-tests");
        let path = dir.path().join("world3d.bin");
        std::fs::write(&path, b"manifest-v28").unwrap();
        for extension in regions::archive_directories() {
            let folder = path.with_extension(extension);
            std::fs::create_dir(&folder).unwrap();
            std::fs::write(folder.join("generation.rkyv"), extension.as_bytes()).unwrap();
        }
        backup_version(&path, b"manifest-v28", 28).unwrap();
        backup_version(&path, b"manifest-v28", 28).unwrap();
        let backup = path.with_extension("v28.bak");
        assert_eq!(std::fs::read(&backup).unwrap(), b"manifest-v28");
        for extension in regions::archive_directories() {
            let copy = backup
                .with_extension(format!("bak.{extension}"))
                .join("generation.rkyv");
            assert_eq!(std::fs::read(copy).unwrap(), extension.as_bytes());
        }
        let lost = backup
            .with_extension("bak.industry")
            .join("generation.rkyv");
        std::fs::remove_file(&lost).unwrap();
        assert!(!archive_backup_complete(&path, &backup).unwrap());
        backup_version(&path, b"manifest-v28", 28).unwrap();
        assert!(!lost.exists());
        assert!(archive_backup_complete(&path, &path.with_extension("v28.1.bak")).unwrap());

        std::fs::write(&backup, b"reserved").unwrap();
        backup_version(&path, b"manifest-v28", 28).unwrap();
        assert_eq!(std::fs::read(&backup).unwrap(), b"reserved");
        assert_eq!(
            std::fs::read(path.with_extension("v28.1.bak")).unwrap(),
            b"manifest-v28"
        );
    }
}
