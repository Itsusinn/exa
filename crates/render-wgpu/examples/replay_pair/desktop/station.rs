//! Validate the CPU operation receipt before running the packaged client on a copy.
use super::storage::{
    archive::{self, Phase},
    disk::{cache, chunk, lock, regions},
    fixture::{copy, create, directory, exact, pin, read},
};
use super::{records, sha256};
#[path = "station/checkpoint.rs"]
mod checkpoint;
use anyhow::{ensure, Context, Result};
use checkpoint::{hammer_hash, hashes, snapshot_with_identity};
use serde_json::{json, Value};
use std::{
    env,
    path::{Path, PathBuf},
};
const LOCKS: [&str; 2] = ["client.uuid.lock", "world3d.bin.lock"];

fn decimal(s: &str) -> Result<i64> {
    let n = s.parse::<i64>()?;
    ensure!(n > 0 && n.to_string() == s);
    Ok(n)
}

fn target() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target")
}

/// Run a distribution capture on an isolated copy of a verified stopped operation.
pub(super) fn packaged(user: &Path, capture: impl FnOnce() -> Result<()>) -> Result<Value> {
    let n = decimal(&env::var("EXA_UTILITY_RUN")?)?;

    let source = target().join("r6-f1b-validation").join(format!("run-{n}"));
    let src = source.join("survival");
    let _source = pin(&src)?;
    let _dest = pin(user)?;
    let _identity = lock(&src.join("1.uuid.lock"))?;
    let _world = lock(&src.join(LOCKS[1]))?;
    let report = source.join("operation.json");
    let digest = env::var("EXA_OPERATION_REPORT_SHA256")?;
    let raw = read(&report, 2 << 20)?;
    ensure!(
        digest.eq_ignore_ascii_case(&sha256(&raw)),
        "Operation report changed"
    );
    let evidence = records::parse(std::str::from_utf8(&raw)?)?;

    records::fields(
        &evidence,
        &json!({"passed":true,"run":format!("run-{n}"),"profile":"cpu-station-v1","stages":25}),
    )?;
    let before = snapshot_with_identity(&src, "1.uuid")?;
    ensure!(evidence["sha256"] == hashes(&before));
    let hammer = hammer_hash(&before)?;
    let snapshot = |p: &Path| snapshot_with_identity(p, "client.uuid");
    copy(user, &before)?;
    for name in LOCKS {
        create(&user.join(name), &[])?;
    }
    ensure!(snapshot(user)? == before);
    let status = capture();
    ensure!(
        snapshot_with_identity(&src, "1.uuid")? == before && read(&report, 2 << 20)? == raw,
        "Original changed"
    );
    let _dest_identity = lock(&user.join(LOCKS[0]))?;
    let _dest_world = lock(&user.join(LOCKS[1]))?;
    status?;
    let after = snapshot(user)?;
    let id = Path::new("client.uuid");
    let manifest = Path::new("world3d.bin");
    ensure!(after[id] == before[id] && hammer_hash(&after)? == hammer);
    ensure!(checkpoint::saved(&after[manifest])? != checkpoint::saved(&before[manifest])?);
    Ok(
        json!({"source":n, "source_sha256":digest,"before":hashes(&before),"after":hashes(&after),
        "identity_same":true,"hammer_sha256":hammer,"locks_released":true,"independent_decode":false}),
    )
}
