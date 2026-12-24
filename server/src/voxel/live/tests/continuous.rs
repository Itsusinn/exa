//! Seed and independently reopen the sandbox used by the native pickup workload.
use super::{world, VoxelWorld, MAX_ITEMS};
use anyhow::{ensure, Context, Result};
use exa_protocol::{GameMode, GroundItem3d, BANDAGE, FIELD_SUPPLIES, ITEM_STACK_LIMIT};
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

const TYPES: [&str; 4] = [FIELD_SUPPLIES, BANDAGE, "exa:stone", "exa:plank"];
const STRIDE: usize = 1561;

fn expected(point: [f32; 3], mixed: bool, taken: usize) -> impl Iterator<Item = GroundItem3d> {
    (0..MAX_ITEMS).filter_map(move |i| {
        let stride = if mixed { STRIDE } else { 1 };
        if i.is_multiple_of(stride) && i / stride < taken {
            return None;
        }
        let near = !mixed || (i.is_multiple_of(stride) && i / stride < ITEM_STACK_LIMIT as usize);
        let position = if near {
            point
        } else {
            [
                36. + (i % 200) as f32 / 8.,
                7. + (i % 4) as f32,
                6. + (i / 200) as f32 / 16.,
            ]
        };
        let key = match (mixed, near, i % 8) {
            (false, _, _) => FIELD_SUPPLIES,
            (_, false, 6) => "legacy:coil",
            (_, false, 7) => "legacy:nut",
            _ => TYPES[i % 4],
        };
        Some(GroundItem3d {
            id: i as u32 + 1,
            item_id: key.into(),
            position,
            instance: None,
        })
    })
}

fn verify(w: &VoxelWorld, mixed: bool, taken: usize) -> Result<()> {
    ensure!(w.mode == GameMode::Sandbox && w.items.len() == MAX_ITEMS - taken);
    let point = w.spawn_position(0).context("Missing spawn")?;
    ensure!(
        w.items.iter().cloned().eq(expected(point, mixed, taken)),
        "Unexpected ground contents"
    );
    Ok(())
}

fn prepare(mixed: bool) -> Result<()> {
    let dir = directory()?;
    fs::create_dir(&dir)?;
    let mut w = world(0);
    let point = w.spawn_position(0).context("Missing spawn")?;
    w.items = expected(point, mixed, 0).collect();
    let file = dir.join("world.bin");
    w.save(&file)?;
    let saved = VoxelWorld::load(&file)?;
    ensure!(saved.saved_players.is_empty());
    verify(&saved, mixed, 0)?;
    eprintln!("Verified {MAX_ITEMS} items, spawn={point:?} mixed={mixed}");
    Ok(())
}

#[test]
#[ignore = "Create a fresh EXA_PICKUP_RUN sandbox"]
fn seed() -> Result<()> {
    prepare(false)
}

#[test]
#[ignore = "Create a fresh EXA_PICKUP_RUN sandbox with scattered drops"]
fn seed_mixed() -> Result<()> {
    prepare(true)
}

fn stopped(mixed: bool) -> Result<()> {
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
    verify(&w, mixed, ITEM_STACK_LIMIT as usize)?;
    let uuid = uuid::Uuid::parse_str(fs::read_to_string(dir.join("client.uuid"))?.trim())?;
    ensure!(w.saved_players.len() == 1);
    let (_, bag) = w
        .saved_players
        .get(uuid.as_bytes())
        .context("Missing profile")?
        .restore()?;
    let kinds = if mixed { 4 } else { 1 };
    for (index, entry) in bag.slots.iter().enumerate() {
        if index >= kinds {
            ensure!(entry.is_none());
            continue;
        }
        let slot = entry.as_ref().context("Missing stack")?;
        ensure!(
            slot.item_id == TYPES[index]
                && slot.instance.is_none()
                && slot.quantity == ITEM_STACK_LIMIT / kinds as u32
        );
    }
    eprintln!("Verified {} saved rows and {kinds} stacks", w.items.len());
    Ok(())
}

#[test]
#[ignore = "Read the stopped EXA_PICKUP_RUN sandbox after the native workload"]
fn audit() -> Result<()> {
    stopped(false)
}

#[test]
#[ignore = "Read the stopped EXA_PICKUP_RUN scattered sandbox"]
fn audit_mixed() -> Result<()> {
    stopped(true)
}
