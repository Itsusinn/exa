//! Verify the closed cross-layer expiry checkpoint. Never advance the clock.
use super::*;
use std::collections::BTreeMap;

fn check_bag(world: &VoxelWorld, id: [u8; 16]) -> Result<()> {
    let player = world
        .saved_players
        .get(&id)
        .context("Missing saved player")?;
    let (_, bag) = player.restore()?;
    let mut actual = BTreeMap::new();
    for item in bag.slots.iter().flatten() {
        *actual.entry(item.item_id.as_str()).or_insert(0u32) += item.quantity;
    }
    let expected = BTreeMap::from([
        ("exa:crowbar", 1),
        ("exa:ration", 2),
        ("exa:drinking_water", 2),
        ("exa:bandage", 2),
    ]);
    ensure!(actual == expected, "Saved inventory mismatch");
    Ok(())
}

#[test]
#[ignore = "Read only after the two-client expiry run and restart"]
fn stopped_expiry() -> Result<()> {
    use exa_model::relief::{Phase, COOLDOWN_TICKS, DELIVERY_TICKS, OFFER_TICKS};
    let id = run_number("EXA_EXPIRY_RUN")?;
    let dir = target()?.join(format!("r10-expiry-{id}"));
    ensure!(fs::symlink_metadata(&dir)?.is_dir());
    let mut locks = Vec::new();
    for name in ["world.bin.lock", "owner.uuid.lock", "witness.uuid.lock"] {
        let path = dir.join(name);
        ensure!(fs::symlink_metadata(&path)?.is_file());
        let file = fs::File::open(path)?;
        ensure!(file.metadata()?.len() == 0);
        file.try_lock().context("Checkpoint in use")?;
        locks.push(file);
    }
    ensure!(fs::symlink_metadata(dir.join("reopened"))?.is_file());
    let owner = identity(&dir, "owner.uuid")?;
    let witness = identity(&dir, "witness.uuid")?;
    ensure!(owner != witness);
    let path = dir.join("world.bin");
    let bytes = fs::read(&path)?;
    ensure!(bytes.starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let manifest: Save = rmp_serde::from_slice(&bytes[8..])?;
    ensure!(manifest.version == 29 && regions::WORLD_VERSION == 29);
    ensure!(manifest.mode == Some(GameMode::Survival) && manifest.seed == SEED);
    let world = VoxelWorld::load(&path)?;
    ensure!(world.saved_players.len() == 2 && world.players.is_empty());
    ensure!(world.frontier.fleet.all().next().is_none() && fs::read(&path)? == bytes);
    let roster = world
        .frontier
        .roster
        .as_ref()
        .context("Missing settlement")?;
    for (uuid, expected) in [(owner, -1), (witness, 0)] {
        check_bag(&world, uuid)?;
        let life = world.survival.lives[&uuid];
        ensure!(life.generation == 1 && life.died_at.is_none());
        let character = roster.check_life(uuid, life).unwrap();
        ensure!(roster.pending(character).next().is_none());
        let reputation = roster
            .standing(character)
            .context("Missing reputation")?
            .reputation;
        ensure!(reputation.score(Faction::ValleyAid) == expected);
        ensure!(reputation.score(Faction::RoadCrew) == 0);
    }
    let snapshot = roster.snapshot(world.clock, &world.survival.lives).unwrap();
    let [row] = snapshot.residents.as_slice() else {
        anyhow::bail!("Expected one patrol")
    };
    let posted = DELIVERY_TICKS + COOLDOWN_TICKS;
    ensure!((posted..posted + OFFER_TICKS).contains(&snapshot.as_of));
    ensure!(row.patrol.identity.network_id == resident(0) && row.serial == 2 && row.revision == 5);
    let Phase::Active(request) = row.phase else {
        anyhow::bail!("Missing reissued notice")
    };
    ensure!(request.opened_at == posted && request.quantity.get() == 2 && request.claim.is_none());
    let stock = Stock::from_fields(row.faction_id, row.stock).unwrap();
    ensure!(stock.count(Good::Bandage) == 11 && stock.count(Good::Drink) == 0);
    eprintln!(
        "Expiry audit tick={} serial=2 posted={posted} scores=-1/0 bandages=11 drinks=0",
        snapshot.as_of
    );
    Ok(())
}
