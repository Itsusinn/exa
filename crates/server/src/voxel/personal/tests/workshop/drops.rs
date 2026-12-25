//! Seed just the checkpoint. Both real clients have to receive and publish every row.
use super::*;
use exa_protocol::GroundItem3d;

fn directory() -> Result<PathBuf> {
    let raw = std::env::var("EXA_PICKUP_RUN")?;
    let id = raw.parse::<i64>()?;
    ensure!(id > 0 && raw == id.to_string());
    Ok(target()?.join(format!("m9t-world-{id}")))
}

fn row(i: usize, count: usize) -> GroundItem3d {
    let mut item_id = [
        "exa:bandage",
        "exa:stone",
        "exa:plank",
        "legacy:coil",
        "legacy:nut",
    ][i % 5];
    if count == 1026 && i != 0 && item_id == "exa:bandage" {
        item_id = "exa:stone";
    }
    let position = if i == 0 || (count == 1026 && i == 1) {
        [16. + i as f32 / 2., 7., 19.]
    } else {
        [
            24. + (i % 200) as f32 / 8.,
            7. + (i % 4) as f32,
            6. + (i / 200) as f32 / 16.,
        ]
    };
    GroundItem3d {
        id: if i == count - 1 {
            u32::MAX
        } else {
            i as u32 + 1
        },
        position,
        item_id: item_id.into(),
        instance: None,
    }
}

fn stage(dir: &Path, count: usize) -> Result<()> {
    ensure!(matches!(count, 1026 | 100_000));
    fs::create_dir(dir)?;
    let ids = [Uuid::new_v4(), Uuid::new_v4()];
    for (file, id) in ["alice.uuid", "bob.uuid"].into_iter().zip(ids) {
        write!(fs::File::create_new(dir.join(file))?, "{id}")?;
    }
    let (mut w, _a) = room_for(0, *ids[0].as_bytes());
    let _b = join(&mut w, 2, *ids[1].as_bytes());
    for (id, x) in [(1, 16.), (2, 19.)] {
        let p = w.players.get_mut(&id).unwrap();
        p.character.body.position = [x, 7., 20.];
        p.character.yaw = 0.;
        ensure!(p.character.inventory.slots[8] == Some(stack("exa:bandage", 2)));
    }
    w.ground
        .replace_items((0..count).map(|i| row(i, count)).collect());
    let file = dir.join("world.bin");
    w.save(&file)?;
    let copy = VoxelWorld::load(&file)?;
    ensure!(
        copy.ground.items_for_test() == w.ground.items_for_test() && copy.saved_players.len() == 2
    );
    fs::File::create_new(dir.join("count"))?.write_all(count.to_string().as_bytes())?;
    Ok(())
}

#[test]
fn edge_snapshot_keeps_ids_and_names() -> Result<()> {
    let tmp = tempfile::tempdir_in(target()?)?;
    let dir = tmp.path().join("edge");
    stage(&dir, 1026)?;
    ensure!(stage(&dir, 1026).is_err());
    let w = VoxelWorld::load(&dir.join("world.bin"))?;
    ensure!(w.ground.items_for_test()[0].id == 1 && w.ground.items_for_test()[1025].id == u32::MAX);
    ensure!(
        w.ground
            .items_for_test()
            .iter()
            .filter(|i| i.item_id == "exa:bandage")
            .count()
            == 1
    );
    ensure!(w.ground.items_for_test()[3].item_id != w.ground.items_for_test()[4].item_id);
    Ok(())
}

#[test]
#[ignore = "Requires a new EXA_PICKUP_RUN and EXA_PICKUP_COUNT"]
fn prepare_drops() -> Result<()> {
    let count = match std::env::var("EXA_PICKUP_COUNT")?.as_str() {
        "1026" => 1026,
        "100000" => 100_000,
        _ => anyhow::bail!("Invalid drop count"),
    };
    stage(&directory()?, count)?;
    eprintln!("Verified {count} ground items on disk, two independent profiles");
    Ok(())
}

#[test]
#[ignore = "Read only after both clients and the server have exited"]
fn stopped_drops() -> Result<()> {
    let dir = directory()?;
    ensure!(fs::symlink_metadata(&dir)?.is_dir());
    let mut locks = Vec::new();
    for file in ["world.bin.lock", "alice.uuid.lock", "bob.uuid.lock"] {
        let f = fs::File::open(dir.join(file))?;
        ensure!(f.metadata()?.len() == 0);
        f.try_lock().context("Profile or world in use")?;
        locks.push(f);
    }
    let (count, taken) = match fs::read_to_string(dir.join("count"))?.as_str() {
        "1026" => (1026, 2),
        "100000" => (100_000, 1),
        _ => anyhow::bail!("Unrecognized checkpoint"),
    };
    let w = VoxelWorld::load(&dir.join("world.bin"))?;
    ensure!(w.saved_players.len() == 2 && w.mode == GameMode::Survival);
    ensure!(w.ground.items_for_test().len() == count - taken);
    for (index, drop) in w.ground.items_for_test().iter().enumerate() {
        ensure!(
            *drop == row(index + taken, count),
            "Saved item mismatch at row {index}"
        );
    }
    let mut tools = Vec::new();
    for (file, owner) in [("alice.uuid", true), ("bob.uuid", false)] {
        let (_, bag) = w.saved_players[&identity(&dir, file)?].restore()?;
        let mut expected = bag.slots.clone();
        expected.fill(None);
        let bar = bag.slots[0].as_ref().context("No starter tool")?;
        ensure!(bar.item_id == "exa:crowbar" && bar.quantity == 1);
        let instance = bar.instance.context("No tool instance")?;
        ensure!(instance.durability == 60 && !tools.contains(&instance.uuid));
        tools.push(instance.uuid);
        expected[0] = Some(bar.clone());
        expected[1] = Some(stack("exa:ration", 2));
        expected[2] = Some(stack("exa:drinking_water", 2));
        expected[8] = Some(stack("exa:bandage", if owner { 3 } else { 2 }));
        if owner && taken == 2 {
            expected[3] = Some(stack("exa:stone", 1));
        }
        ensure!(bag.slots == expected, "Unexpected inventory for {file}");
    }
    eprintln!(
        "Restored all {} ground rows and both inventories after {taken} pickups",
        w.ground.items_for_test().len()
    );
    Ok(())
}
