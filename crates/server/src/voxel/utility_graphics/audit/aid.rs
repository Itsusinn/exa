//! Decode a stopped survival checkpoint with the production loader, without ticking or saving.
use super::*;
use std::env;

struct Profile {
    world: &'static str,
    identity: &'static str,
    lock: &'static str,
}

const UI: Profile = Profile {
    world: "world.bin",
    identity: "id",
    lock: "id.uuid.lock",
};

fn target() -> Result<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    local(&path, true)?;
    Ok(path)
}

fn loopback(root: &Path, name: &str) -> Result<PathBuf> {
    let tail = name
        .strip_prefix("aid-")
        .context("Expected first aid directory")?;
    ensure!(tail.len() == 8 && tail.bytes().all(|b| b.is_ascii_alphanumeric()));
    let dir = root.join("linux-r10");
    local(&dir, true)?;
    let dir = dir.join(name);
    local(&dir, true)?;
    let mut selected = None;
    for entry in fs::read_dir(dir)? {
        let e = entry?;
        if let Some(id) = e
            .file_name()
            .to_str()
            .and_then(|s| s.strip_prefix("inventory-"))
        {
            let parts: Vec<_> = id.split('-').collect();
            ensure!(
                parts.len() == 3
                    && parts
                        .iter()
                        .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            );
            ensure!(
                selected.replace(e.path()).is_none(),
                "Ambiguous first aid run"
            );
        }
    }
    selected.context("Missing first aid run")
}

fn decode(dir: &Path, profile: &Profile) -> Result<i32> {
    local(dir, true)?;
    let _locks = lock_pair(dir, profile.world, profile.lock)?;
    let snapshot = || snapshot_files(dir, profile.world, profile.identity, profile.lock, 37);
    let before = snapshot()?;
    let world_path = dir.join(profile.world);
    let bytes = &before[&world_path].1;
    ensure!(bytes.starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let manifest: Save = rmp_serde::from_slice(&bytes[8..])?;
    ensure!(
        manifest.version == 29
            && regions::WORLD_VERSION == 29
            && manifest.mode == Some(GameMode::Survival)
            && manifest.seed == 12345
    );
    let key = manifest
        .player_archive
        .context("Missing player generation")?;
    let generation = Uuid::parse_str(&key)?;
    ensure!(!generation.is_nil() && generation.to_string() == key);
    ensure!(
        manifest.chunk_archive.as_ref() == Some(&key)
            && manifest.entity_archive.as_ref() == Some(&key)
            && manifest.industry_archive.as_ref() == Some(&key)
            && manifest.frontier.is_some_and(|f| f.generation == key)
    );
    for ext in ["chunks", "entities", "frontier", "players", "industry"] {
        ensure!(before.contains_key(&world_path.with_extension(ext).join(format!("{key}.rkyv"))));
    }
    let raw = std::str::from_utf8(&before[&dir.join(profile.identity)].1)?;
    let id = Uuid::parse_str(
        raw.strip_suffix('\n')
            .context("Missing identity terminator")?,
    )?;
    ensure!(
        id.get_version_num() == 4
            && id.get_variant() == uuid::Variant::RFC4122
            && raw == format!("{id}\n")
    );
    let mut w = VoxelWorld::load(&world_path)?;
    ensure!(w.players.is_empty() && w.saved_players.len() == 1 && w.terrain.equipment.is_empty());
    let saved = w
        .saved_players
        .get(id.as_bytes())
        .context("Unrelated profile")?;
    let (body, bag) = saved.restore()?;
    ensure!(
        body.grounded
            && bag.selected == 0
            && bag.revision == 0
            && bag.slots.iter().flatten().count() == 4
    );
    for (i, name, n) in [
        (0, "exa:crowbar", 1),
        (1, "exa:ration", 2),
        (2, "exa:drinking_water", 2),
        (8, "exa:bandage", 1),
    ] {
        let item = bag.slots[i].as_ref().context("Missing survival supply")?;
        ensure!(item.item_id == name && item.quantity == n && item.instance.is_some() == (i == 0));
    }
    let tool = bag.slots[0].as_ref().unwrap().instance.unwrap();
    ensure!(tool.durability == 60 && tool.uuid != [0; 16] && &tool.uuid != id.as_bytes());
    let hp = saved.health as i32;
    ensure!((1..=97).contains(&hp) && hp as f32 == saved.health);
    let tick = w.tick;
    let _rx = join(&mut w, id)?;
    let p = &w.players[&1];
    ensure!(
        w.tick == tick
            && p.profile.uuid == Some(*id.as_bytes())
            && p.character.hp == hp
            && !p.actions.flying
            && p.character.life.generation == 1
            && p.character.life.died_at.is_none()
            && p.character.inventory == bag
            && p.character.body.position == body.position
    );
    let n = w.needs_view(p);
    ensure!(
        n.near_spawn
            && n.request_id == 0
            && n.feedback.is_empty()
            && n.dressing.is_none()
            && n.rest.is_none()
    );
    let leg = n.wounds[4];
    ensure!(
        leg.damage == 12
            && leg.bandaged
            && leg.bleeding == 0
            && n.wounds
                .iter()
                .enumerate()
                .all(|(i, v)| i == 4 || *v == Default::default())
    );
    ensure!(
        before == snapshot()?,
        "First aid archive changed during review"
    );
    ensure!(package::hashes(dir, &before)?.as_object().unwrap().len() == 11);
    Ok(hp)
}

#[test]
#[ignore = "Requires a closed natural_bandage_and_reopen checkpoint"]
fn stopped_ui_aid() -> Result<()> {
    let dir = loopback(&target()?, &env::var("EXA_AID_UI_RUN")?)?;
    let hp = decode(&dir, &UI)?;
    eprintln!(
        "First aid checkpoint verified: HP {}, 11 files, two released locks",
        hp
    );
    Ok(())
}

#[test]
fn ambiguous_loopback_and_held_locks_are_rejected() -> Result<()> {
    let temp = tempfile::tempdir_in(target()?)?;
    let root = temp.path();
    let dir = root.join("linux-r10/aid-AB123456");
    let first = dir.join("inventory-12-1234567-0");
    fs::create_dir_all(&first)?;
    ensure!(loopback(root, "aid-AB123456")? == first);
    ensure!(loopback(root, "aid-../..//.").is_err());
    fs::create_dir(dir.join("inventory-13-1234568-0"))?;
    ensure!(loopback(root, "aid-AB123456").is_err());
    File::create_new(first.join(UI.lock))?;
    File::create_new(first.join("world.bin.lock"))?;
    let held = File::open(first.join(UI.lock))?;
    held.try_lock()?;
    ensure!(lock_pair(&first, UI.world, UI.lock).is_err());
    drop(held);
    let pair = lock_pair(&first, UI.world, UI.lock)?;
    ensure!(pair.len() == 2 && lock_pair(&first, UI.world, UI.lock).is_err());
    Ok(())
}
