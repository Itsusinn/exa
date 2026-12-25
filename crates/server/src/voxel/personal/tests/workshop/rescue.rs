//! A cold owner and a helper whose only free space is one ration.
use super::*;

fn stage(dir: &Path) -> Result<()> {
    fs::create_dir(dir)?;
    let ids = [Uuid::new_v4(), Uuid::new_v4()];
    for (name, id) in ["alice.uuid", "bob.uuid"].into_iter().zip(ids) {
        write!(fs::File::create_new(dir.join(name))?, "{id}")?;
    }
    let (mut w, _a) = room_for(1, *ids[0].as_bytes());
    let _b = join(&mut w, 2, *ids[1].as_bytes());
    w.terrain.set([28, 6, 32], SNOW);
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.position = [28.5, 7., 32.5];
    for _ in 0..6000 {
        p.regulate(&w.terrain, w.clock, false);
        if p.character.thermal.cold() == Cold::Severe {
            break;
        }
    }
    ensure!(p.character.thermal.cold() == Cold::Severe && p.character.hp == 100);
    p.character.hp = 4;
    let p = w.players.get_mut(&2).unwrap();
    p.character.body.position = [30., 7., 32.5];
    p.character.yaw = -std::f32::consts::FRAC_PI_2;
    for (i, slot) in p.character.inventory.slots.iter_mut().enumerate().skip(1) {
        slot.get_or_insert_with(|| stack("exa:ration", 1)).quantity = if i == 1 { 63 } else { 64 };
    }
    let initial = [1, 2].map(|i| w.players[&i].character.inventory.clone());
    let file = dir.join("world.bin");
    w.save(&file)?;
    let mut w = VoxelWorld::load(&file)?;
    ensure!(w.saved_players.len() == 2 && w.mode == GameMode::Survival);
    let _a = join(&mut w, 1, identity(dir, "alice.uuid")?);
    let _b = join(&mut w, 2, identity(dir, "bob.uuid")?);
    ensure!(
        w.players[&1].character.hp == 4 && w.players[&1].character.thermal.cold() == Cold::Severe
    );
    ensure!(initial == [1, 2].map(|i| w.players[&i].character.inventory.clone()));
    fs::File::create_new(dir.join("inventory.mpk"))?.write_all(&rmp_serde::to_vec(&initial)?)?;
    Ok(())
}

#[test]
fn cold_checkpoint_reopens_with_only_one_free_unit() -> Result<()> {
    let tmp = tempfile::tempdir_in(target()?)?;
    let dir = tmp.path().join("rescue");
    stage(&dir)?;
    ensure!(stage(&dir).is_err());
    let mut w = VoxelWorld::load(&dir.join("world.bin"))?;
    let mut owner = join(&mut w, 1, identity(&dir, "alice.uuid")?);
    let mut helper = join(&mut w, 2, identity(&dir, "bob.uuid")?);
    for _ in 0..(10 * TICKS_PER_SECOND) {
        w.tick();
        while owner.try_recv().is_ok() {}
        while helper.try_recv().is_ok() {}
    }
    ensure!(
        w.awaiting_successor(1) && !w.awaiting_successor(2),
        "Owner state {:?}",
        w.players.get(&1).map(|p| (
            p.character.hp,
            p.character.thermal,
            p.character.body.position
        ))
    );
    let s = w.survival_view(&w.players[&2]).unwrap();
    ensure!(s.remains.len() == 1 && s.remains[0].reachable && s.remains[0].stacks == 4);
    ensure!(w.collect_remains(2));
    let full = w.players[&2].character.inventory.clone();
    ensure!(full.slots[1].as_ref().unwrap().quantity == 64 && full.revision == 1);
    // The bag consumes the action even when no items fit.
    ensure!(w.collect_remains(2) && w.players[&2].character.inventory == full);
    ensure!(
        w.players[&2].actions.container_error.contains("背包已满"),
        "Missing full inventory warning"
    );
    let after = full.slots;
    let file = dir.join("world.bin");
    w.save(&file)?;
    let mut reopened = VoxelWorld::load(&file)?;
    let _a = join(&mut reopened, 1, identity(&dir, "alice.uuid")?);
    let _b = join(&mut reopened, 2, identity(&dir, "bob.uuid")?);
    ensure!(
        reopened.awaiting_successor(1) && reopened.players[&2].character.inventory.slots == after
    );
    let dead = reopened.survival_view(&reopened.players[&1]).unwrap();
    ensure!(dead.death_cause == Some(DeathCause::Hypothermia) && dead.life.generation == 1);
    let observer = reopened.survival_view(&reopened.players[&2]).unwrap();
    ensure!(observer.death_cause.is_none() && observer.remains == s.remains);
    reopened.new_character(1, 1);
    reopened.new_character(1, 1);
    ensure!(reopened.players[&1].character.life.generation == 2 && reopened.collect_remains(1));
    ensure!(!reopened.collect_remains(1) && !reopened.collect_remains(2));
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_RESCUE_RUN for two independent clients"]
fn prepare_rescue() -> Result<()> {
    let value = std::env::var("EXA_RESCUE_RUN")?;
    let id = value.parse::<i64>()?;
    ensure!(id > 0 && value == id.to_string());
    stage(&target()?.join(format!("m9j-world-{id}")))?;
    eprintln!("Prepared rescue {id}: hypothermia, two lives, one free unit");
    Ok(())
}
