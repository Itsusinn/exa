//! Keep the initial inventories independent of the live world. Reuse the
//! original overlap proof and the seven-tool audit for both native clients.
use super::*;
use anyhow::ensure;
use std::{io::Write, path::PathBuf};

const USERS: [&str; 2] = ["alice", "bob"];

fn validate_progress(samples: &[Sample], ticks: i64) -> Result<()> {
    ensure!((2..=300).contains(&samples.len()), "Invalid sample count");
    ensure!(
        samples.iter().all(|s| s.second >= 0
            && s.second <= i64::MAX / 60
            && s.ticks == ticks
            && (1..=ticks).contains(&s.remaining)),
        "Invalid sample"
    );
    ensure!(
        samples
            .windows(2)
            .all(|w| w[0].second <= w[1].second && w[0].remaining >= w[1].remaining),
        "Progress reversed"
    );
    ensure!(
        samples[0].remaining - samples.last().unwrap().remaining >= 20,
        "Insufficient progress"
    );
    Ok(())
}

#[test]
fn reject_backwards_clock_or_incomplete_job_samples() -> Result<()> {
    let sample = |second, remaining| Sample {
        second,
        remaining,
        ticks: 60,
    };
    let valid = [sample(9, 59), sample(10, 45), sample(10, 39)];
    validate_progress(&valid, 60)?;
    ensure!(validate_progress(&valid, 135).is_err());
    ensure!(validate_progress(&valid[..2], 60).is_err());
    ensure!(validate_progress(&[sample(9, 59), sample(8, 39)], 60).is_err());
    ensure!(validate_progress(&[sample(9, 59), sample(10, 32), sample(10, 39)], 60).is_err());
    Ok(())
}

fn directory() -> Result<PathBuf> {
    let raw = std::env::var("EXA_BENCH_RUN")?;
    let id = raw.parse::<i64>()?;
    ensure!(id > 0 && id.to_string() == raw);
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    ensure!(target.symlink_metadata()?.is_dir());
    Ok(target.join(format!("m9m-world-{id}")))
}

fn prepare(dir: &Path) -> Result<()> {
    fs::create_dir(dir)?;
    let initial = dir.join("initial");
    fs::create_dir(&initial)?;
    let ids = ROLES.map(|_| *Uuid::new_v4().as_bytes());
    ensure!(ids[0] != ids[1]);
    let fixture = checkpoint_for(&initial, ids)?;
    for (name, id) in USERS.into_iter().zip(ids) {
        write!(
            fs::File::create_new(dir.join(format!("{name}.uuid")))?,
            "{}",
            Uuid::from_bytes(id)
        )?;
    }
    fixture.original.save(&dir.join("world.bin"))?;
    let loaded = VoxelWorld::load(&dir.join("world.bin"))?;
    ensure!(loaded.containers == fixture.original.containers && loaded.saved_players.len() == 2);
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_BENCH_RUN"]
fn prepare_bench() -> Result<()> {
    prepare(&directory()?)
}

fn stopped(phase: &str) -> Result<()> {
    let dir = directory()?;
    let initial = dir.join("initial");
    ensure!(dir.symlink_metadata()?.is_dir() && initial.symlink_metadata()?.is_dir());
    let mut locks = vec![];
    for name in ["world.bin.lock", "alice.uuid.lock", "bob.uuid.lock"] {
        let file = dir.join(name);
        ensure!(file.symlink_metadata()?.is_file());
        let lock = fs::File::open(file)?;
        ensure!(lock.metadata()?.len() == 0);
        lock.try_lock().context("Crafting checkpoint in use")?;
        locks.push(lock);
    }
    for (role, ticks) in ROLES.into_iter().zip([135, 60]) {
        let samples: Vec<Sample> = serde_json::from_value(read(&dir, "active", role)?)?;
        validate_progress(&samples, ticks)?;
    }
    let world = dir.join("world.bin");
    let before = fs::read(&world)?;
    ensure!(before.starts_with(b"DNG3D001\xdc\x00\x10\x1d") && regions::WORLD_VERSION == 29);
    let original = VoxelWorld::load(&initial.join("world3d.bin"))?;
    ensure!(original.saved_players.len() == 2 && original.mode() == GameMode::Survival);
    let mut profiles = USERS.map(|name| (name.to_owned(), format!("{name}.uuid"), [0; 16]));
    for (role, (_, file, id)) in ROLES.into_iter().zip(&mut profiles) {
        let text = fs::read_to_string(dir.join(file))?;
        let uuid = Uuid::parse_str(&text)?;
        ensure!(
            uuid.get_version_num() == 4
                && uuid.to_string() == text
                && text == fs::read_to_string(initial.join(format!("{role}.uuid")))?
        );
        *id = *uuid.as_bytes();
        ensure!(original.saved_players.contains_key(id));
    }
    ensure!(profiles[0].2 != profiles[1].2);
    let feet = original.saved_players[&profiles[0].2].restore()?.0.position;
    let chest = *original
        .containers
        .iter()
        .find(|(pos, c)| {
            c.items == [stack("exa:stone", 1)]
                && c.revision == 0
                && original.terrain.get(**pos) == CHEST
                && exa_simulation::container_reachable(&original.terrain, feet, **pos)
        })
        .context("Missing original stone chest")?
        .0;
    audit_world(
        &dir,
        &Fixture {
            chest,
            feet,
            original,
        },
        phase,
        &world,
        profiles,
    )?;
    ensure!(before == fs::read(world)?);
    eprintln!("Checked one stone, two overlapping jobs, a single drop and seven unique tools");
    Ok(())
}

#[test]
#[ignore = "Requires a stopped bench_live world"]
fn audit_live() -> Result<()> {
    stopped("live")
}

#[test]
#[ignore = "Requires a stopped bench_reopen world"]
fn audit_reopen() -> Result<()> {
    stopped("reopen")
}

#[test]
fn independent_initial_inventory_and_reuse_protection() -> Result<()> {
    let temp = tempfile::tempdir_in(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"))?;
    let dir = temp.path().join("bench");
    prepare(&dir)?;
    ensure!(prepare(&dir).is_err());
    let initial = VoxelWorld::load(&dir.join("initial/world3d.bin"))?;
    let mut copy = VoxelWorld::load(&dir.join("world.bin"))?;
    for (role, name) in ROLES.into_iter().zip(USERS) {
        let text = fs::read_to_string(dir.join(format!("{name}.uuid")))?;
        let id = Uuid::parse_str(&text)?.into_bytes();
        let (tx, _rx) = mpsc::channel(128);
        copy.register_profile(u32::from(role), id, name.into(), tx)?;
        let p = &copy.players[&u32::from(role)];
        let (body, bag) = initial.saved_players[&id].restore()?;
        ensure!(p.character.inventory == bag && p.character.body.position == body.position);
        ensure!(p.character.hp == if role == 1 { 2 } else { 100 });
    }
    Ok(())
}
