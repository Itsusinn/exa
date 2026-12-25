//! Shared immutable mmap envelope. The file handle outlives all archived borrows.
use exa_codec::archive::{self, Error, HEADER};

use anyhow::{Context, Result};
use std::{
    fs::{File, OpenOptions},
    path::Path,
};

pub(crate) fn write_new(path: &Path, magic: &[u8; 8], bytes: &[u8]) -> Result<()> {
    /* Validate before creating a file and compute the checked size only once.
     * Origin Rust:
     * anyhow::ensure!(bytes.len() as u64 + HEADER as u64 <= MAX_BYTES, "archive too large");
     */
    let (header, length) = archive::encode(magic, bytes.len()).context("archive too large")?;
    create_and_write(path, |file| {
        /* Reuse the size checked by the encoder.
         * Origin Rust: file.set_len((HEADER + bytes.len()) as u64)?;
         */
        file.set_len(length)?;
        // Newly created exclusive file; no writer/map is retained by the caller.
        let mut map = unsafe { memmap2::MmapOptions::new().map_mut(&file)? };
        /* Copy only the Vest prefix before writing the payload directly to the map.
         * Origin Rust:
         * map[..8].copy_from_slice(magic);
         * map[8..HEADER].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
         */
        map[..HEADER].copy_from_slice(&header);
        map[HEADER..].copy_from_slice(bytes);
        map.flush()?;
        drop(map);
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
    // The writer drops its map and file before cleanup. Under the world lock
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

#[cfg(test)]
mod tests;
