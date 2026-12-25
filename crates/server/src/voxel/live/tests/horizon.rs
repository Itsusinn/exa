//! Reconstruct only the visited neighborhoods without any distant preview requests.
use super::{column_at, GameMode, VoxelWorld};
use anyhow::{ensure, Context, Result};
use exa_protocol::{Body, PlayerInventory, FIELD_SUPPLIES};
use std::{fs, path::Path};

fn audit(check: impl FnOnce(&VoxelWorld, Body, PlayerInventory) -> Result<()>) -> Result<()> {
    audit_profile(None, None, |_, w, body, bag| check(w, body, bag))
}

fn audit_profile(
    subdir: Option<&str>,
    fixture: Option<[u8; 16]>,
    check: impl FnOnce(&Path, &VoxelWorld, Body, PlayerInventory) -> Result<()>,
) -> Result<()> {
    let raw = std::env::var("EXA_TERRAIN_RUN")?;
    let id = raw.parse::<i64>()?;
    ensure!(id > 0 && raw == id.to_string());
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    let dir = target.join(format!("r10-terrain-{id}"));
    for path in [&target, &dir] {
        ensure!(fs::symlink_metadata(path)?.is_dir());
    }
    let dir = if let Some(folder) = subdir {
        let path = dir.join(folder);
        ensure!(fs::symlink_metadata(&path)?.is_dir());
        path
    } else {
        dir
    };
    let mut locks = Vec::new();
    for name in ["world.bin.lock", "client.uuid.lock"] {
        let path = dir.join(name);
        ensure!(fs::symlink_metadata(&path)?.is_file());
        let file = fs::File::open(path)?;
        file.try_lock()?;
        ensure!(file.metadata()?.len() == 0);
        locks.push(file);
    }
    let identity = dir.join("client.uuid");
    let path = dir.join("world.bin");
    ensure!(fs::symlink_metadata(&identity)?.is_file() && fs::symlink_metadata(&path)?.is_file());
    let raw = fs::read_to_string(&identity)?;
    let uuid = uuid::Uuid::parse_str(raw.trim())?;
    ensure!(
        raw == format!("{uuid}\n")
            && fixture.map_or_else(|| uuid.get_version_num() == 4, |id| *uuid.as_bytes() == id)
    );
    let bytes = fs::read(&path)?;
    ensure!(bytes.starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let w = VoxelWorld::load(&path)?;
    ensure!(w.world_seed == 12345 && w.mode() == GameMode::Sandbox);
    ensure!(w.players.is_empty() && w.saved_players.len() == 1);
    let (body, bag) = w
        .saved_players
        .get(uuid.as_bytes())
        .context("Missing profile")?
        .restore()?;
    check(&dir, &w, body, bag)?;
    ensure!(fs::read(&path)? == bytes && fs::read_to_string(&identity)? == raw);
    eprintln!("All terrain cells and the landing profile verified");
    Ok(())
}

fn terrain(
    w: &VoxelWorld,
    mut expected: VoxelWorld,
    centers: &[[i32; 2]],
    count: usize,
) -> Result<()> {
    generate(&mut expected, centers)?;
    compare(w, &expected, centers, count)
}

fn generate(expected: &mut VoxelWorld, centers: &[[i32; 2]]) -> Result<()> {
    for &[x, z] in centers {
        for dx in -3..=3 {
            for dz in -3..=3 {
                expected.ensure_column([x + dx, z + dz])?;
            }
        }
    }
    Ok(())
}

fn compare(
    w: &VoxelWorld,
    expected: &VoxelWorld,
    centers: &[[i32; 2]],
    count: usize,
) -> Result<()> {
    let columns = w.terrain.columns();
    let planned = expected.terrain.columns();
    eprintln!(
        "Centers {centers:?}, planned {} columns, saved {} columns and {} sections",
        planned.len(),
        columns.len(),
        w.terrain.blocks.len()
    );
    ensure!(
        columns == planned,
        "Unexpected columns: {:?}, missing: {:?}",
        columns.difference(&planned).take(8).collect::<Vec<_>>(),
        planned.difference(&columns).take(8).collect::<Vec<_>>()
    );
    ensure!(columns.len() == count && w.terrain.blocks.len() == count * 8);
    for (origin, section) in &expected.terrain.blocks {
        ensure!(
            w.terrain.blocks.get(origin) == Some(section),
            "Terrain mismatch at {origin:?}"
        );
    }

    Ok(())
}

#[test]
#[ignore = "Read the stopped EXA_TERRAIN_RUN after terrain recovery"]
fn audit_rebuilt_world() -> Result<()> {
    audit(|w, body, bag| {
        ensure!(
            body.grounded
                && body
                    .position
                    .into_iter()
                    .zip([-191.5, 43.002, 0.5])
                    .all(|(a, b)| (a - b).abs() < 0.1)
        );
        ensure!(bag == Default::default());
        let expected = VoxelWorld::new(12345)?;
        let spawn = column_at(expected.spawn_position(0).context("Missing spawn")?);
        let forest = [-12, 0];
        terrain(w, expected, &[spawn, forest], 98)
    })
}

#[test]
#[ignore = "Read the stopped EXA_TERRAIN_RUN after the natural spawn trip"]
fn audit_natural_spawn() -> Result<()> {
    audit(|w, body, bag| {
        let expected = VoxelWorld::new(12345)?;
        let spawn = expected.spawn_position(0).context("Missing spawn")?;
        let [x, y, z] = spawn;
        ensure!(
            crate::voxel::terrain::standing_position(
                &w.terrain,
                x.floor() as i32,
                z.floor() as i32
            ) == Some(spawn)
        );
        ensure!(
            body.grounded
                && body
                    .position
                    .into_iter()
                    .zip(spawn)
                    .all(|(a, b)| (a - b).abs() < 0.1)
        );
        ensure!(
            expected.ground.items_for_test().len() == 1
                && expected.ground.items_for_test()[0].position == spawn
                && expected.ground.items_for_test()[0].item_id == FIELD_SUPPLIES
        );
        ensure!(w.ground.items_for_test().is_empty() && bag.iter().count() == 1);
        let item = bag.iter().next().context("Missing collected supply")?;
        ensure!(item.item_id == FIELD_SUPPLIES && item.quantity == 1 && item.instance.is_none());
        ensure!(
            !expected.containers.is_empty()
                && expected
                    .containers
                    .iter()
                    .all(|(p, c)| w.containers.get(p) == Some(c))
        );
        let view = [x + 12., y + 25., z + 24.];
        terrain(w, expected, &[column_at(spawn), column_at(view)], 63)
    })
}

#[test]
#[ignore = "Read the stopped EXA_TERRAIN_RUN after visiting all eight ecology sites"]
fn audit_biomes() -> Result<()> {
    audit(|w, body, bag| {
        ensure!(
            body.grounded
                && body
                    .position
                    .into_iter()
                    .zip([328.5, 14., 327.5])
                    .all(|(a, b)| (a - b).abs() < 0.1)
        );
        ensure!(bag == Default::default());
        let expected = VoxelWorld::new(12345)?;
        ensure!(w.ground.items_for_test() == expected.ground.items_for_test());
        let spawn = column_at(expected.spawn_position(0).context("Missing spawn")?);
        let centers = [
            spawn,
            [-12, 1],
            [-12, 0],
            [0, 12],
            [12, 1],
            [-8, 12],
            [12, 0],
            [-24, -37],
            [20, 20],
        ];
        // Grassland and forest share six rows, as do desert and snow.
        terrain(w, expected, &centers, 9 * 49 - 2 * 42)
    })
}

#[test]
#[ignore = "Read the stopped EXA_TERRAIN_RUN after visiting the castles and villages"]
fn audit_settlements() -> Result<()> {
    use exa_protocol::{InventoryEntry, AIR, CROWBAR};
    audit(|w, body, bag| {
        ensure!(
            body.grounded
                && body
                    .position
                    .into_iter()
                    .zip([945.5, 36., -1458.5])
                    .all(|(a, b)| (a - b).abs() < 0.1)
        );
        let mut expected = VoxelWorld::new(12345)?;
        ensure!(w.ground.items_for_test() == expected.ground.items_for_test());
        let spawn = column_at(expected.spawn_position(0).context("Missing spawn")?);
        let centers = [
            spawn,
            [4, -33],
            [-22, 10],
            [56, -89],
            [-36, 58],
            [2, -35],
            [-33, 60],
            [59, -92],
        ];
        generate(&mut expected, &centers)?;
        let wall = [-528, 39, 975];
        let block = expected.terrain.get(wall);
        ensure!(block != AIR);
        let item_id = expected
            .registry
            .block_item_id(block)
            .context("Missing wall item")?
            .to_owned();
        expected.terrain.set(wall, AIR);
        let mut inventory = PlayerInventory::default();
        inventory.slots[0] = Some(InventoryEntry {
            item_id,
            quantity: 1,
            instance: None,
        });
        let chest = expected
            .containers
            .get_mut(&[945, 36, -1461])
            .context("No pantry")?;
        let stacks = chest.items.len();
        ensure!(
            stacks > 0
                && chest.items[0].item_id == CROWBAR
                && chest.items[0].instance.is_some_and(|i| i.durability == 15)
        );
        for entry in chest.items.drain(..) {
            let limit = expected.registry.stack_limit(&entry.item_id);
            ensure!(
                exa_simulation::inventory::insert(limit, &mut inventory.slots, &entry)
                    == entry.quantity
            );
            chest.revision += 1;
        }
        ensure!(
            bag == inventory,
            "Wrong items or tool identity after withdrawal"
        );
        ensure!(
            w.containers == expected.containers,
            "Unexpected container change"
        );
        eprintln!(
            "Verified one mined wall, {stacks} stacks and {} containers",
            w.containers.len()
        );
        compare(w, &expected, &centers, 331)
    })
}

#[test]
#[ignore = "Read the stopped EXA_TERRAIN_RUN after negative streaming walk"]
fn audit_negative_streaming() -> Result<()> {
    let uuid = [91; 16];
    audit_profile(None, Some(uuid), |dir, w, body, bag| {
        let source = dir.join("source");
        let source_path = source.join("world.bin");
        ensure!(
            fs::symlink_metadata(&source)?.is_dir()
                && fs::symlink_metadata(&source_path)?.is_file()
        );
        let source_bytes = fs::read(&source_path)?;
        ensure!(source_bytes.starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
        let mut expected = VoxelWorld::load(&source_path)?;
        ensure!(expected.world_seed == 12345 && expected.mode() == GameMode::Sandbox);
        let (old_body, old_bag) = expected
            .saved_players
            .get(&uuid)
            .context("Missing baseline negative profile")?
            .restore()?;
        ensure!(old_body.position[0] < -32.0);
        let [old_center, z] = column_at(old_body.position);
        ensure!([old_center, z] == [-3, 1] && old_body.grounded);
        let destination = (old_center * 16) as f32 - 2.0;
        ensure!(
            body.grounded
                && body.position[0] < destination
                && bag == old_bag
                && bag == Default::default(),
            "Unexpected final streaming body {body:?}"
        );
        let new_center = column_at(body.position);
        ensure!(new_center == [old_center - 1, z]);
        ensure!((body.position[2] - old_body.position[2]).abs() < 0.1);
        let old_columns = expected.terrain.columns().len();
        let centers = [new_center, [old_center, z]];
        generate(&mut expected, &centers)?;
        let count = expected.terrain.columns().len();
        ensure!(
            count == old_columns + 7,
            "Expected newly generated negative columns beyond {old_columns}"
        );
        ensure!(
            w.ground.items_for_test() == expected.ground.items_for_test()
                && w.containers == expected.containers,
            "Unexpected item or container change during streaming walk"
        );
        eprintln!(
            "Verified negative walk from {:?} to {:?}, preserved {old_columns} baseline columns, total {count} columns",
            old_body.position, body.position
        );
        compare(w, &expected, &centers, count)?;
        ensure!(fs::read(&source_path)? == source_bytes);
        Ok(())
    })
}

#[test]
#[ignore = "Read the stopped EXA_TERRAIN_RUN after the Vulkan editing test"]
fn audit_editing() -> Result<()> {
    use exa_protocol::{InventoryEntry, AIR};
    audit_profile(Some("editing"), None, |_, w, body, bag| {
        let mut expected = VoxelWorld::new(12345)?;
        let spawn = expected.spawn_position(0).context("Missing spawn")?;
        ensure!(
            body.grounded
                && body
                    .position
                    .into_iter()
                    .zip(spawn)
                    .all(|(a, b)| (a - b).abs() < 0.1)
        );
        let cell = [
            spawn[0].floor() as i32 + 1,
            spawn[1].round() as i32 - 1,
            spawn[2].floor() as i32,
        ];
        let block = expected.terrain.get(cell);
        let item_id = expected
            .registry
            .block_item_id(block)
            .context("Unknown mined block")?
            .to_owned();
        expected.terrain.set(cell, AIR);
        let mut inventory = PlayerInventory::default();
        inventory.slots[0] = Some(InventoryEntry {
            item_id,
            quantity: 1,
            instance: None,
        });
        ensure!(
            bag == inventory
                && w.ground.items_for_test() == expected.ground.items_for_test()
                && w.containers == expected.containers
        );
        eprintln!("Verified one removal at {cell:?}, one item and intact containers and drops");
        terrain(w, expected, &[column_at(spawn)], 49)
    })
}
