//! Checkpoint I/O. The mapped file handle outlives all archived borrows.
use exa_codec::archive::{self, Error, HEADER};

use anyhow::{Context, Result};
use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::Path,
};

/// Each MessagePack payload holds exactly one value, including nested design records.
pub(crate) fn decode_exact<T: serde::de::DeserializeOwned>(
    mut bytes: &[u8],
    decode_error: &'static str,
    trailing_error: &'static str,
) -> Result<T> {
    let value = rmp_serde::from_read(&mut bytes).context(decode_error)?;
    anyhow::ensure!(bytes.is_empty(), trailing_error);
    Ok(value)
}

pub(crate) fn write_new(path: &Path, magic: &[u8; 8], bytes: &[u8]) -> Result<()> {
    let (header, _) = archive::encode(magic, bytes.len()).context("archive too large")?;
    create_and_write(path, |mut file| {
        // Small NTFS files may be resident. Avoid relying on writable mmap
        // writeback for their contents. Sync before publishing the manifest.
        file.write_all(&header)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })
}

fn create_and_write(path: &Path, write: impl FnOnce(File) -> Result<()>) -> Result<()> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let file = options.open(path)?;
    // The writer drops its file before cleanup. Under the world lock
    // this path is ours until a successful return hands it to the caller.
    write(file).inspect_err(|write_error| {
        if let Err(error) = std::fs::remove_file(path) {
            tracing::warn!(?path, %write_error, %error, "could not remove incomplete archive");
        }
    })
}

pub(crate) struct MappedArchive {
    map: memmap2::Mmap,
    // Windows share restrictions must remain active until all mapped references
    // are gone. Drop order releases the map before the file handle.
    _file: File,
}

impl MappedArchive {
    pub(crate) fn open(path: &Path, magic: &[u8; 8]) -> Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1); // read sharing only: deny writes and deletion
        }
        let file = options.open(path).context("open archive")?;
        let length = file.metadata()?.len();
        /* Reject invalid sizes before mapping, using the decoder's bounds.
         * Origin Rust:
         * anyhow::ensure!((HEADER as u64..=MAX_BYTES).contains(&length), "invalid archive length");
         */
        anyhow::ensure!(archive::valid_length(length), "invalid archive length");
        #[cfg(windows)]
        // The retained file handle prevents mutation/truncation while mapped.
        let map = unsafe { memmap2::MmapOptions::new().map(&file)? };
        #[cfg(not(windows))]
        let map = {
            use std::io::Read;
            let mut map = memmap2::MmapOptions::new()
                .len(length as usize)
                .map_anon()?;
            (&file).read_exact(&mut map)?;
            map.make_read_only()?
        };
        /* Keep the public errors in the I/O adapter, in decoder order.
         * Origin Rust:
         * anyhow::ensure!(&map[..8] == magic, "invalid archive magic");
         * let payload = u64::from_le_bytes(map[8..HEADER].try_into()?);
         * anyhow::ensure!(payload == length - HEADER as u64, "truncated archive");
         */
        archive::decode(&map, magic).map_err(|error| match error {
            Error::Length => anyhow::anyhow!("invalid archive length"),
            Error::Magic => anyhow::anyhow!("invalid archive magic"),
            Error::Payload => anyhow::anyhow!("truncated archive"),
        })?;
        Ok(Self { map, _file: file })
    }
    pub(crate) fn payload(&self) -> &[u8] {
        &self.map[HEADER..]
    }
}

/// Snapshot only the isolated test tree, including sidecars and temporary files.
#[cfg(test)]
pub(crate) fn snapshot_files(
    root: &Path,
) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let path = entry.path();
        if kind.is_dir() {
            files.extend(snapshot_files(&path));
        } else {
            assert!(kind.is_file(), "unexpected test entry: {}", path.display());
            let contents = std::fs::read(&path).unwrap();
            files.insert(path, contents);
        }
    }
    files
}

#[cfg(test)]
mod tests;
