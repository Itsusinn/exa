//! Hold the checked report open throughout the CPU route.
use super::super::{
    archive::{plain, single},
    fixture::Hashes,
};
use crate::check::station::checkpoint::bind;
use anyhow::{ensure, Result};
use std::{fs::File, io::Read, path::Path};

pub(super) fn verify(dir: &Path, hashes: &Hashes) -> Result<File> {
    let expected = std::env::var("EXA_STATION_REPORT_SHA256")?;
    let mut file = plain(&dir.join("native-station.json"), false)?;
    single(&file)?;
    let len = file.metadata()?.len();
    ensure!(len <= 1 << 20);
    let mut raw = Vec::new();
    file.by_ref().take(len + 1).read_to_end(&mut raw)?;
    ensure!(raw.len() as u64 == len);
    bind(&raw, &expected, dir, hashes)?;
    Ok(file)
}
