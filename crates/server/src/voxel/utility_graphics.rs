//! F1 checkpoint. From the workspace root in PowerShell, use a fresh number:
//! $env:EXA_UTILITY_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
//! cargo test -p exa-server --lib --jobs 2 voxel::utility_graphics::utility_start -- --ignored --exact --nocapture
//! Use the printed absolute EXA_SAVE_PATH and EXA_IDENTITY_PATH together.
//! No client or construction work runs in the checkpoint preparation test.
use super::*;
use std::{fs, io::Write, path::PathBuf};
use uuid::Uuid;

mod audit;
mod layout;

const Y: i32 = 48;
const START: [f32; 3] = [30.5, Y as f32, 43.5];
const SOURCE: [i32; 3] = [26, Y - 1, 39];
const RAW: [(&str, u32); 6] = [
    ("exa:wood", 4),
    ("exa:stone", 4),
    ("exa:iron_ore", 12),
    ("exa:copper_ore", 4),
    ("exa:furniture/toolbox", 1),
    ("exa:coal_ore", 1),
];

fn root() -> Result<PathBuf> {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target/r6-f0-validation");
    fs::create_dir_all(&base)?;
    Ok(base)
}

fn initial_bag() -> PlayerInventory {
    let mut bag = PlayerInventory::default();
    // Slots 9..=14 (zero-based). Leave all nine hotbar slots for crafted items.
    for (slot, (item_id, quantity)) in bag.slots[HOTBAR_SLOTS..].iter_mut().zip(RAW) {
        *slot = Some(InventoryEntry {
            item_id: item_id.into(),
            quantity,
            instance: None,
        });
    }
    bag
}

fn platform() -> Grid {
    // All 16 columns are resident before world creation. No generated structures,
    // legacy chest, drops or settlement inventory under the construction area.
    let mut map = Grid::empty();
    for x in 0..64 {
        for z in 0..64 {
            map.set([x, Y - 2, z], STONE);
            let tile = match (x, z) {
                (24..=26, 39..=40) => WATER,
                (27..=33, 40) | (30, 37) => PLANK,
                (27 | 29 | 32, 39) | (27..=32, 38) => SANDSTONE,
                (30, 43) => MOSS_STONE,
                _ => STONE,
            };
            map.set([x, Y - 1, z], tile);
            if (matches!(x, 20 | 40) && (30..=48).contains(&z))
                || (matches!(z, 30 | 48) && (20..=40).contains(&x))
            {
                map.set([x, Y, z], STONE);
                map.set([x, Y + 1, z], SANDSTONE);
            }
        }
    }
    // Unequal corner markers flank the shoreline (-X) and the dry detour (+X).
    for y in Y..Y + 5 {
        map.set([20, y, 30], WOOD);
        map.set([40, y, 30], MOSS_STONE);
    }
    map.set([20, Y + 5, 30], LEAVES);
    map
}

type Receiver = mpsc::Receiver<ServerMessage>;

fn join(w: &mut VoxelWorld, uuid: Uuid) -> Result<Receiver> {
    let (tx, rx) = mpsc::channel(1024);
    w.register_profile(1, *uuid.as_bytes(), "Utility".into(), tx)?;
    Ok(rx)
}

fn create(dir: &Path) -> Result<()> {
    // Exclusive reservation before writing anything. Even an incomplete run
    // is never reused. No save/identity path comes from the environment.
    fs::create_dir(dir)?;
    let save = dir.join("survival");
    fs::create_dir(&save)?;
    let uuid = Uuid::new_v4();
    write!(fs::File::create_new(save.join("1.uuid"))?, "{uuid}")?;
    let mut w = VoxelWorld::with_map(12345, platform())?;
    w.mode = GameMode::Survival;
    w.npcs.clear();
    w.ground.items_for_test_mut().clear();
    let _rx = join(&mut w, uuid)?;
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.position = START;
    p.character.inventory = initial_bag();
    w.save(&save.join("world3d.bin"))?;
    Ok(())
}

fn reopen(dir: &Path) -> Result<(VoxelWorld, Receiver)> {
    let path = dir.join("survival/world3d.bin");
    let uuid = Uuid::parse_str(&fs::read_to_string(dir.join("survival/1.uuid"))?)?;
    let manifest: Save = rmp_serde::from_slice(&fs::read(&path)?[8..])?;
    assert_eq!(manifest.version, 29);
    assert_eq!(
        manifest.frontier.unwrap().generation,
        *manifest.industry_archive.as_ref().unwrap()
    );
    let generation = manifest.industry_archive.unwrap();
    let archive = crate::industry_data::read(
        &path
            .with_extension("industry")
            .join(format!("{generation}.rkyv")),
    )?;
    assert_eq!(archive.data_version, 8);
    assert!(archive.equipment.is_empty());
    assert_eq!(
        archive.ledger,
        crate::industry_data::ExchangeLedger::default()
    );
    let mut w = VoxelWorld::load(&path)?;
    assert_eq!(w.mode(), GameMode::Survival);
    assert_eq!(w.clock, WorldClock::default());
    assert_eq!(w.clock.calendar(), (1, 8, 0));
    assert_eq!(w.spawn_sites[0], [28.5, Y as f32, 32.5]);
    assert!(
        w.npcs.is_empty() && w.ground.items_for_test().is_empty() && w.terrain.equipment.is_empty()
    );
    assert_eq!(w.terrain.get(SOURCE), WATER);
    assert_eq!(w.terrain.get([26, Y, 39]), AIR);
    assert_eq!(w.saved_players.len(), 1);
    assert!(w.saved_players.contains_key(uuid.as_bytes()));
    let rx = join(&mut w, uuid)?;
    let p = &w.players[&1];
    assert_eq!(p.character.body.position, START);
    assert!(
        p.character.body.grounded
            && !p.actions.flying
            && !exa_simulation::overlaps_grid(START, &w.terrain)
    );
    assert_eq!(p.character.hp, 100);
    assert_eq!(p.character.life.generation, 1);
    assert!(p.character.life.died_at.is_none());
    assert_eq!(p.character.needs, needs::Needs::new(1));
    assert_eq!(p.character.recovery, recovery::Recovery::new(1));
    assert_eq!(p.character.thermal, thermal::Thermal::new(1));
    assert_eq!(p.character.injuries, injury::Injuries::new(1));
    assert_eq!(p.character.progression, Progression::new(1).unwrap());
    assert_eq!(p.character.inventory, initial_bag());
    let view = w.needs_view(p);
    assert!(view.near_spawn && view.claim_in == 0);
    Ok((w, rx))
}

#[test]
fn raw_only_checkpoint_reopens_and_refuses_reuse() -> Result<()> {
    let temp = tempfile::tempdir_in(root()?)?;
    let dir = temp.path().join("checkpoint");
    create(&dir)?;
    let error = create(&dir).unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    reopen(&dir)?;
    Ok(())
}

#[test]
#[ignore = "writes a persistent, never-reused single-player checkpoint for the F1 graphics run"]
fn utility_start() -> Result<()> {
    let key = std::env::var("EXA_UTILITY_RUN")?;
    let id = key.parse::<i64>()?;
    anyhow::ensure!(
        id > 0 && key == id.to_string(),
        "expected a canonical positive decimal run number"
    );
    let dir = root()?.join(format!("run-{id}"));
    create(&dir)?;
    reopen(&dir)?;
    println!(
        "EXA_SAVE_PATH={}",
        dir.join("survival/world3d.bin").display()
    );
    println!(
        "EXA_IDENTITY_PATH={}",
        dir.join("survival/1.uuid").display()
    );
    println!(
        "UTILITY_START=PASS {} feet={START:?} slots[9..=14]={RAW:?}",
        dir.display()
    );
    Ok(())
}
