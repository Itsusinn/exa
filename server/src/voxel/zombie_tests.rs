//! Real Forward+ peers. Only read the world after standalone shutdown.
//! The independent reference world below never becomes a server fixture.
use super::expedition_tests::{round, rows, Encounter};
use super::*;
use serde_json::Value;
use std::{fs, path::PathBuf};

const GUARD: u32 = 0x817e780c;
const BOX: [i32; 3] = [-385, 34, 198];
const COLUMNS: [[i32; 2]; 2] = [[-25, 12], [-24, 12]];

#[derive(Deserialize)]
struct Observation {
    uuid: String,
    player: u32,
    peer: u32,
    position: [f32; 3],
    peer_position: [f32; 3],
    slots: Value,
    revision: u64,
    items: Value,
}

fn audit(dir: &Path, stages: &[&str], reference: &VoxelWorld) -> Result<VoxelWorld> {
    audit_path(dir, stages, reference, &dir.join("world3d.bin"))
}

fn audit_path(
    dir: &Path,
    stages: &[&str],
    reference: &VoxelWorld,
    world: &Path,
) -> Result<VoxelWorld> {
    let saved = VoxelWorld::load(world)?;
    assert_eq!(saved.mode(), GameMode::Sandbox);
    assert_eq!(saved.world_seed, 12345);
    assert_eq!(saved.saved_players.len(), 2);
    let uuid = reference
        .captured_entities()?
        .into_iter()
        .find(|a| a.network_id == GUARD)
        .context("reference guard missing")?
        .uuid;
    for column in COLUMNS {
        assert!(saved.terrain.has_column(column));
    }
    let entities = saved.captured_entities()?;
    assert!(entities
        .iter()
        .all(|a| a.uuid != uuid && a.network_id != GUARD));
    let stock = &reference.containers[&BOX].items;
    assert_eq!(stock.len(), 1);
    assert_eq!(stock[0].instance.unwrap().durability, 35);
    for (pos, original) in &reference.containers {
        let current = &saved.containers[pos];
        if *pos == BOX {
            assert_eq!(current.revision, 1);
            assert!(current.items.is_empty());
            assert_eq!(
                saved.terrain.get(BOX),
                FurnitureKind::Toolbox.block(FurnitureFacing::PosX)
            );
        } else {
            assert_eq!(current, original);
        }
    }
    for stage in stages {
        let mut observations = Vec::new();
        for role in [1, 2] {
            let identity = fs::read_to_string(dir.join(format!("{role}.uuid")))?;
            let profile = &saved.saved_players[uuid::Uuid::parse_str(identity.trim())?.as_bytes()];
            let (body, bag) = profile.restore()?;
            let mut expected = PlayerInventory::default();
            if role == 1 {
                expected.slots[0] = Some(stock[0].clone());
            }
            assert!(
                bag.slots == expected.slots,
                "Unexpected inventory for role {role}"
            );
            assert_eq!(profile.name, format!("Court{role}"));
            let data = fs::read(dir.join(format!("{stage}-{role}.json")))?;
            let view: Observation = serde_json::from_slice(&data)?;
            assert!(
                view.uuid == identity.trim(),
                "Wrong profile for role {role}"
            );
            assert!(view.slots == rows(&bag), "Slot mismatch for role {role}");
            assert!(distance(view.position, body.position) < 0.01);
            assert_eq!(view.revision, saved.containers[&BOX].revision);
            assert_eq!(view.items, serde_json::json!([]));
            println!(
                "DISK {stage} role={role} feet={:?} occupied={}",
                body.position,
                bag.slots.iter().flatten().count()
            );
            observations.push(view);
        }
        for i in 0..2 {
            let me = &observations[i];
            let other = &observations[1 - i];
            assert_ne!(me.player, other.player);
            assert_eq!(me.peer, other.player);
            assert!(distance(me.peer_position, other.position) < 0.01);
        }
    }
    println!(
        "DISK columns={COLUMNS:?} guard={GUARD} absent entities={} containers={} box=empty@1",
        entities.len(),
        saved.containers.len()
    );
    Ok(saved)
}

#[test]
#[ignore = "requires just build, GODOT_BIN and a Windows graphics session"]
fn zombie_graphics() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let godot = PathBuf::from(std::env::var_os("GODOT_BIN").context("set GODOT_BIN")?);
    let server = root.join("target/debug/exa-server.exe");
    anyhow::ensure!(
        server.is_file() && godot.is_file(),
        "run just build and set GODOT_BIN"
    );
    let dir = root
        .join("target/r4-g1")
        .join(uuid::Uuid::new_v4().to_string());
    fs::create_dir_all(dir.parent().unwrap())?;
    fs::create_dir(&dir)?;
    println!("ZOMBIE_EVIDENCE={}", dir.display());
    println!("server={} godot={}", server.display(), godot.display());
    round(root, &dir, &godot, &server, "live", Encounter::Keep)?;
    let mut reference = VoxelWorld::new(12345)?;
    for column in COLUMNS {
        reference.ensure_column(column)?;
    }
    let live = audit(&dir, &["live", "reconnect"], &reference)?;
    round(root, &dir, &godot, &server, "reopen", Encounter::Keep)?;
    assert_ne!(
        fs::read(dir.join("live.der"))?,
        fs::read(dir.join("reopen.der"))?
    );
    let reopened = audit(&dir, &["live", "reconnect", "reopen"], &reference)?;
    assert_eq!(live.containers, reopened.containers);
    println!("ZOMBIE_AUDIT=PASS");
    Ok(())
}

fn audit_native(stages: &[&str]) -> Result<()> {
    let raw = std::env::var("EXA_COURT_RUN")?;
    let id = raw.parse::<i64>()?;
    anyhow::ensure!(id > 0 && raw == id.to_string());
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target");
    let dir = target.join(format!("m9l-world-{id}"));
    anyhow::ensure!(target.symlink_metadata()?.is_dir() && dir.symlink_metadata()?.is_dir());
    let mut locks = vec![];
    for name in ["world.bin.lock", "1.uuid.lock", "2.uuid.lock"] {
        let path = dir.join(name);
        anyhow::ensure!(path.symlink_metadata()?.is_file());
        let f = fs::File::open(path)?;
        anyhow::ensure!(f.metadata()?.len() == 0);
        f.try_lock().context("Court checkpoint in use")?;
        locks.push(f);
    }
    let world = dir.join("world.bin");
    let before = fs::read(&world)?;
    anyhow::ensure!(
        before.starts_with(b"DNG3D001\xdc\x00\x10\x1d") && regions::WORLD_VERSION == 29
    );
    let mut reference = VoxelWorld::new(12345)?;
    for column in COLUMNS {
        reference.ensure_column(column)?;
    }
    audit_path(&dir, stages, &reference, &world)?;
    anyhow::ensure!(before == fs::read(&world)?);
    Ok(())
}

#[test]
#[ignore = "Requires the stopped native courtyard encounter"]
fn audit_live() -> Result<()> {
    audit_native(&["live", "reconnect"])
}

#[test]
#[ignore = "Requires the same stopped native courtyard after restart"]
fn audit_reopen() -> Result<()> {
    audit_native(&["live", "reconnect", "reopen"])
}
