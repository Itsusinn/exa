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
    let saved = VoxelWorld::load(&dir.join("world3d.bin"))?;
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
            assert_eq!(bag.slots, expected.slots);
            assert_eq!(profile.name, format!("Court{role}"));
            let data = fs::read(dir.join(format!("{stage}-{role}.json")))?;
            let view: Observation = serde_json::from_slice(&data)?;
            assert_eq!(view.uuid, identity.trim());
            assert_eq!(view.slots, rows(&bag));
            assert!(distance(view.position, body.position) < 0.01);
            assert_eq!(view.revision, saved.containers[&BOX].revision);
            assert_eq!(view.items, serde_json::json!([]));
            println!(
                "DISK {stage} role={role} uuid={} feet={:?} slots={}",
                view.uuid, body.position, view.slots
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
