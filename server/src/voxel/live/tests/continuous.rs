//! Seed and independently reopen the sandbox used by the native pickup workload.
use super::{world, VoxelWorld, MAX_ITEMS};
use anyhow::{ensure, Context, Result};
use exa_protocol::{GameMode, FIELD_SUPPLIES, ITEM_STACK_LIMIT};
use std::{fs, path::PathBuf};

fn directory() -> Result<PathBuf> {
    let raw = std::env::var("EXA_PICKUP_RUN")?;
    let id = raw.parse::<i64>()?;
    ensure!(id > 0 && raw == id.to_string());
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target");
    ensure!(fs::symlink_metadata(&root)?.is_dir());
    Ok(root.join(format!("r10-continuous-{id}")))
}

fn verify(w: &VoxelWorld, taken: usize) -> Result<()> {
    ensure!(w.mode == GameMode::Sandbox && w.items.len() == MAX_ITEMS - taken);
    let point = w.spawn_position(0).context("Missing spawn")?;
    for (i, row) in w.items.iter().enumerate() {
        ensure!(
            row.id as usize == i + taken + 1
                && row.position == point
                && row.item_id == FIELD_SUPPLIES
                && row.instance.is_none(),
            "Bad ground row {i}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "Create a fresh EXA_PICKUP_RUN sandbox"]
fn seed() -> Result<()> {
    let dir = directory()?;
    fs::create_dir(&dir)?;
    let mut w = world(MAX_ITEMS);
    let point = w.spawn_position(0).context("Missing spawn")?;
    for item in &mut w.items {
        item.position = point;
    }
    let file = dir.join("world.bin");
    w.save(&file)?;
    let saved = VoxelWorld::load(&file)?;
    ensure!(saved.saved_players.is_empty());
    verify(&saved, 0)?;
    eprintln!("Verified {MAX_ITEMS} supplies at {point:?}");
    Ok(())
}

#[test]
#[ignore = "Read the stopped EXA_PICKUP_RUN sandbox after the native workload"]
fn audit() -> Result<()> {
    let dir = directory()?;
    ensure!(fs::symlink_metadata(&dir)?.is_dir());
    let mut locks = Vec::new();
    for file in ["world.bin.lock", "client.uuid.lock"] {
        let handle = fs::File::open(dir.join(file))?;
        ensure!(handle.metadata()?.len() == 0);
        handle.try_lock()?;
        locks.push(handle);
    }
    let w = VoxelWorld::load(&dir.join("world.bin"))?;
    verify(&w, ITEM_STACK_LIMIT as usize)?;
    let uuid = uuid::Uuid::parse_str(fs::read_to_string(dir.join("client.uuid"))?.trim())?;
    ensure!(w.saved_players.len() == 1);
    let (_, bag) = w
        .saved_players
        .get(uuid.as_bytes())
        .context("Missing profile")?
        .restore()?;
    let slot = bag.slots[0].as_ref().context("Missing stack")?;
    ensure!(
        slot.item_id == FIELD_SUPPLIES
            && slot.instance.is_none()
            && slot.quantity == ITEM_STACK_LIMIT
            && bag.slots[1..].iter().all(Option::is_none)
    );
    eprintln!(
        "Verified {} saved rows and {} supplies",
        w.items.len(),
        slot.quantity
    );
    Ok(())
}
