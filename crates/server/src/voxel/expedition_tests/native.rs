//! Stage once, then audit the stopped warehouse independently of both clients.
use super::*;
use anyhow::ensure;
use std::io::Write;
use uuid::Uuid;

fn directory() -> Result<PathBuf> {
    let raw = std::env::var("EXA_WAREHOUSE_RUN")?;
    let id = raw.parse::<i64>()?;
    ensure!(id > 0 && id.to_string() == raw);
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    ensure!(target.symlink_metadata()?.is_dir());
    Ok(target.join(format!("m9k-world-{id}")))
}

fn prepare(dir: &Path) -> Result<()> {
    fs::create_dir(dir)?;
    let initial = dir.join("initial");
    fs::create_dir(&initial)?;
    let ids = ROLES.map(|_| *Uuid::new_v4().as_bytes());
    let (w, _peers) = checkpoint_for(&initial, ids)?;
    for (name, id) in ["alice", "bob"].into_iter().zip(ids) {
        write!(
            fs::File::create_new(dir.join(format!("{name}.uuid")))?,
            "{}",
            Uuid::from_bytes(id)
        )?;
    }
    w.save(&dir.join("world.bin"))?;
    let copy = VoxelWorld::load(&dir.join("world.bin"))?;
    ensure!(copy.containers == w.containers && copy.saved_players.len() == 2);
    Ok(())
}

#[test]
fn warehouse_preserves_original_and_rejects_reuse() -> Result<()> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let temp = tempfile::tempdir_in(target)?;
    let dir = temp.path().join("warehouse");
    prepare(&dir)?;
    ensure!(prepare(&dir).is_err());
    let initial = VoxelWorld::load(&dir.join("initial/world3d.bin"))?;
    let mut w = VoxelWorld::load(&dir.join("world.bin"))?;
    ensure!(initial.containers == w.containers);
    for (i, name) in ["alice", "bob"].into_iter().enumerate() {
        let id = Uuid::parse_str(&fs::read_to_string(dir.join(format!("{name}.uuid")))?)?;
        let player = i as u32 + 1;
        let (tx, _rx) = mpsc::channel(128);
        w.register_profile(player, *id.as_bytes(), name.into(), tx)?;
        let p = &w.players[&player];
        ensure!(
            p.character.hp == 2
                && p.character.body.position == FEET[i]
                && w.needs_view(p).damage_in == 60
        );
        ensure!(p.character.inventory == initial.saved_players[id.as_bytes()].restore()?.1);
    }
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_WAREHOUSE_RUN"]
fn prepare_warehouse() -> Result<()> {
    prepare(&directory()?)?;
    eprintln!("Warehouse checkpoint prepared, one tool and two dehydrated survivors");
    Ok(())
}

fn stopped(stages: &[&str]) -> Result<()> {
    let dir = directory()?;
    let initial = dir.join("initial");
    ensure!(dir.symlink_metadata()?.is_dir() && initial.symlink_metadata()?.is_dir());
    let mut locks = vec![];
    for name in ["world.bin.lock", "alice.uuid.lock", "bob.uuid.lock"] {
        let path = dir.join(name);
        ensure!(path.symlink_metadata()?.is_file());
        let f = fs::File::open(path)?;
        ensure!(f.metadata()?.len() == 0);
        f.try_lock().context("World or identity in use")?;
        locks.push(f);
    }
    let mut ids = [[0u8; 16]; 2];
    let mut w = VoxelWorld::load(&initial.join("world3d.bin"))?;
    for (i, name) in ["alice", "bob"].into_iter().enumerate() {
        let role = ROLES[i];
        let text = fs::read_to_string(dir.join(format!("{name}.uuid")))?;
        let uuid = Uuid::parse_str(&text)?;
        ensure!(
            uuid.get_version_num() == 4
                && uuid.to_string() == text
                && text == fs::read_to_string(initial.join(format!("{role}.uuid")))?
        );
        ids[i] = *uuid.as_bytes();
        let (tx, _rx) = mpsc::channel(128);
        w.register_profile(u32::from(role), ids[i], name.into(), tx)?;
    }
    let file = dir.join("world.bin");
    for path in [&file, &initial.join("world3d.bin")] {
        let bytes = fs::read(path)?;
        ensure!(bytes.starts_with(b"DNG3D001\xdc\x00\x10\x1d") && regions::WORLD_VERSION == 29);
    }
    audit_saved(&dir, stages, &w, &file, ids)?;
    eprintln!(
        "Checked {} reports and {} original containers, one successor and one recovery",
        2 * stages.len(),
        w.containers.len()
    );
    Ok(())
}

#[test]
#[ignore = "Requires a stopped live warehouse run"]
fn audit_live() -> Result<()> {
    stopped(&["live", "reconnect"])
}

#[test]
#[ignore = "Requires a stopped reopened warehouse run"]
fn audit_reopen() -> Result<()> {
    stopped(&["live", "reconnect", "reopen"])
}
