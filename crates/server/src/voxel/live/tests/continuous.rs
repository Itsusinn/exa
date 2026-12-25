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
    ensure!(w.mode == GameMode::Sandbox && w.ground.items_for_test().len() == MAX_ITEMS - taken);
    let point = w.spawn_position(0).context("Missing spawn")?;
    ensure!(
        w.ground
            .items_for_test()
            .iter()
            .cloned()
            .eq(expected(point, mixed, taken)),
        "Unexpected ground contents"
    );
    Ok(())
}

fn prepare(mixed: bool) -> Result<()> {
    let dir = directory()?;
    fs::create_dir(&dir)?;
    let mut w = world(0);
    let point = w.spawn_position(0).context("Missing spawn")?;
    w.ground.replace_items(expected(point, mixed, 0).collect());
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
    eprintln!(
        "Verified {} saved rows and {kinds} stacks",
        w.ground.items_for_test().len()
    );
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

fn shares(owners: &[u8]) -> Result<[Vec<(&'static str, u32)>; 2]> {
    ensure!(owners.len() == 64 && owners[0] == 0 && owners.iter().all(|x| *x <= 1));
    ensure!(owners[1..63]
        .as_chunks::<2>()
        .0
        .iter()
        .all(|p| p[0] != p[1]));
    let mut bags: [Vec<(&str, u32)>; 2] = Default::default();
    for (i, &owner) in owners.iter().enumerate() {
        let bag = &mut bags[owner as usize];
        let key = TYPES[(i * STRIDE) % TYPES.len()];
        match bag.iter_mut().find(|(kind, _)| *kind == key) {
            Some((_, qty)) => *qty += 1,
            None => bag.push((key, 1)),
        }
    }
    Ok(bags)
}

#[test]
fn validate_pair_shares() -> Result<()> {
    let mut owners: Vec<_> = (0..64).map(|i| i % 2).collect();
    let [a, b] = shares(&owners)?;
    ensure!(a == [(TYPES[0], 16), (TYPES[2], 16)] && b == [(TYPES[1], 16), (TYPES[3], 16)]);
    for (i, bad) in [(0, 1), (1, 0), (62, 1), (63, 2)] {
        let old = owners[i];
        owners[i] = bad;
        ensure!(shares(&owners).is_err());
        owners[i] = old;
    }
    ensure!(shares(&owners[..63]).is_err());
    Ok(())
}

#[test]
#[ignore = "Read only after the two-client mixed run and authority restart"]
fn audit_pair() -> Result<()> {
    let dir = directory()?;
    ensure!(fs::symlink_metadata(&dir)?.is_dir());
    for name in ["alice", "bob"] {
        ensure!(fs::symlink_metadata(dir.join(name))?.is_dir());
    }
    let mut locks = vec![];
    for file in [
        "world.bin.lock",
        "alice/client.uuid.lock",
        "bob/client.uuid.lock",
    ] {
        let path = dir.join(file);
        ensure!(fs::symlink_metadata(&path)?.is_file());
        let handle = fs::File::open(path)?;
        ensure!(handle.metadata()?.len() == 0);
        handle.try_lock()?;
        locks.push(handle);
    }
    for (name, size) in [
        ("reopened", 0),
        ("owners.bin", 64),
        ("alice/client.uuid", 37),
        ("bob/client.uuid", 37),
    ] {
        let m = fs::symlink_metadata(dir.join(name))?;
        ensure!(m.is_file() && m.len() == size);
    }
    let owners = fs::read(dir.join("owners.bin"))?;
    let expected = shares(&owners)?;
    let path = dir.join("world.bin");
    let before = fs::read(&path)?;
    ensure!(before.starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let w = VoxelWorld::load(&path)?;
    verify(&w, true, 64)?;
    ensure!(w.saved_players.len() == 2 && w.players.is_empty());
    for (name, bag) in ["alice", "bob"].into_iter().zip(expected) {
        let raw = fs::read_to_string(dir.join(name).join("client.uuid"))?;
        let uuid = uuid::Uuid::parse_str(raw.trim())?;
        ensure!(raw == format!("{uuid}\n") && uuid.get_version_num() == 4);
        let player = w
            .saved_players
            .get(uuid.as_bytes())
            .context("Missing participant")?;
        ensure!(player.name == name);
        let (_, saved) = player.restore()?;
        ensure!(saved.revision == 0 && saved.selected == 0);
        for (i, slot) in saved.slots.iter().enumerate() {
            match (slot, bag.get(i)) {
                (Some(entry), Some((key, n))) => ensure!(
                    entry.item_id == *key && entry.quantity == *n && entry.instance.is_none()
                ),
                (None, None) => {}
                _ => anyhow::bail!("Unexpected stack at {i}"),
            }
        }
        eprintln!("Participant {name} saved {bag:?}");
    }
    ensure!(fs::read(&path)? == before && fs::read(dir.join("owners.bin"))? == owners);
    eprintln!(
        "Verified {} rows, two profiles and three locks",
        w.ground.items_for_test().len()
    );
    Ok(())
}
