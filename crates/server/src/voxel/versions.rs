//! Save format boundary. Check the first manifest field before decoding its payload.
use super::regions;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::{io::Write, path::Path};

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
    for suffix in 0..1000 {
        let backup = path.with_extension(if suffix == 0 {
            format!("v{version}.bak")
        } else {
            format!("v{version}.{suffix}.bak")
        });
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup)
        {
            Ok(mut file) => {
                // Keep an independent copy of every immutable archive directory,
                // not only a manifest that still depends on the live directories.
                for extension in regions::archive_directories() {
                    let source = path.with_extension(extension);
                    if !source.try_exists()? {
                        continue;
                    }
                    let destination = backup.with_extension(format!("bak.{extension}"));
                    std::fs::create_dir(&destination)?;
                    for entry in std::fs::read_dir(source)? {
                        let entry = entry?;
                        anyhow::ensure!(
                            entry.file_type()?.is_file(),
                            "unexpected archive directory entry"
                        );
                        let dest = destination.join(entry.file_name());
                        let data = std::fs::read(entry.path())?;
                        let mut copy = std::fs::OpenOptions::new()
                            .create_new(true)
                            .write(true)
                            .open(dest)?;
                        copy.write_all(&data)?;
                        copy.sync_all()?;
                    }
                }
                file.write_all(bytes)
                    .context("back up old world before migration")?;
                file.sync_all()?;
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if std::fs::read(&backup)? == bytes && archive_backup_complete(path, &backup)? {
                    return Ok(());
                }
            }
            Err(e) => return Err(e).context("create old world backup"),
        }
    }
    anyhow::bail!("no free world backup filename")
}

fn archive_backup_complete(path: &Path, backup: &Path) -> Result<bool> {
    for extension in regions::archive_directories() {
        let source = path.with_extension(extension);
        if !source.try_exists()? {
            continue;
        }
        let destination = backup.with_extension(format!("bak.{extension}"));
        for entry in std::fs::read_dir(source)? {
            let entry = entry?;
            let dest = destination.join(entry.file_name());
            if !dest.is_file() || std::fs::read(dest)? != std::fs::read(entry.path())? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn archive_backup_is_complete_idempotent_and_preserves_reserved_copies() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/backup-tests");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(root).unwrap();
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
