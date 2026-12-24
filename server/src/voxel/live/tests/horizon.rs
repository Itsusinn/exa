//! Reconstruct only the two visited neighborhoods without any distant preview requests.
use super::{column_at, GameMode, VoxelWorld};
use anyhow::{ensure, Context, Result};
use std::{fs, path::Path};

#[test]
#[ignore = "Read the stopped EXA_TERRAIN_RUN after terrain recovery"]
fn audit_rebuilt_world() -> Result<()> {
    let raw = std::env::var("EXA_TERRAIN_RUN")?;
    let id = raw.parse::<i64>()?;
    ensure!(id > 0 && raw == id.to_string());
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target");
    let dir = target.join(format!("r10-terrain-{id}"));
    for path in [&target, &dir] {
        ensure!(fs::symlink_metadata(path)?.is_dir());
    }
    let mut locks = Vec::new();
    for name in ["world.bin.lock", "client.uuid.lock"] {
        let path = dir.join(name);
        ensure!(fs::symlink_metadata(&path)?.is_file());
        let file = fs::File::open(path)?;
        file.try_lock()?;
        ensure!(file.metadata()?.len() == 0);
        locks.push(file);
    }
    let identity = dir.join("client.uuid");
    let path = dir.join("world.bin");
    ensure!(fs::symlink_metadata(&identity)?.is_file() && fs::symlink_metadata(&path)?.is_file());
    let raw = fs::read_to_string(&identity)?;
    let uuid = uuid::Uuid::parse_str(raw.trim())?;
    ensure!(raw == format!("{uuid}\n") && uuid.get_version_num() == 4);
    let bytes = fs::read(&path)?;
    ensure!(bytes.starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let w = VoxelWorld::load(&path)?;
    ensure!(w.world_seed == 12345 && w.mode() == GameMode::Sandbox);
    ensure!(w.players.is_empty() && w.saved_players.len() == 1);
    let (body, bag) = w
        .saved_players
        .get(uuid.as_bytes())
        .context("Missing profile")?
        .restore()?;
    ensure!(
        body.grounded
            && body
                .position
                .into_iter()
                .zip([-191.5, 43.002, 0.5])
                .all(|(a, b)| (a - b).abs() < 0.1)
    );
    ensure!(bag == Default::default());
    let mut expected = VoxelWorld::new(12345)?;
    let spawn = column_at(expected.spawn_position(0).context("Missing spawn")?);
    let forest = [-12, 0];
    for [x, z] in [spawn, forest] {
        for dx in -3..=3 {
            for dz in -3..=3 {
                expected.ensure_column([x + dx, z + dz])?;
            }
        }
    }
    let columns = w.terrain.columns();
    let planned = expected.terrain.columns();
    eprintln!(
        "Spawn {spawn:?}, forest {forest:?}, planned {} columns, saved {} columns and {} sections",
        planned.len(),
        columns.len(),
        w.terrain.blocks.len()
    );
    ensure!(
        columns == planned,
        "Unexpected columns: {:?}, missing: {:?}",
        columns.difference(&planned).take(8).collect::<Vec<_>>(),
        planned.difference(&columns).take(8).collect::<Vec<_>>()
    );
    ensure!(columns.len() == 98 && w.terrain.blocks.len() == 98 * 8);
    for (origin, section) in &expected.terrain.blocks {
        ensure!(
            w.terrain.blocks.get(origin) == Some(section),
            "Terrain mismatch at {origin:?}"
        );
    }
    ensure!(fs::read(&path)? == bytes && fs::read_to_string(&identity)? == raw);
    eprintln!("All terrain cells and the landing profile verified");
    Ok(())
}
