//! Default seed, quarter-turned northwest room. Freeze one real location so
//! geometry, draws, player interactions and archive boundaries agree.
use super::*;

const CHEST_POS: [i32; 3] = [945, 36, -1461];
const COLUMN: [i32; 2] = [59, -92];
const FEET: [f32; 3] = [945.5, 36., -1458.5];

fn save_dir() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r3a");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

#[test]
fn village_survival_walk_fixture_and_kitchen_shelter() {
    let mut w = VoxelWorld::new(12345).unwrap();
    w.mode = GameMode::Survival;
    let (tx, _rx) = mpsc::channel(512);
    w.register_profile(1, [1; 16], "Explorer".into(), tx)
        .unwrap();
    let start = [916.5, 36., -1443.5];
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.position = start;
    p.character.inventory.slots.fill(None);
    p.hurt(injury::Damage::Enemy(GameMode::Survival));
    for _ in 0..36_000 {
        assert_eq!(p.character.needs.tick(true), 0);
    }
    w.warm_region(column_at(w.players[&1].character.body.position));
    w.stream_chunks();
    assert_eq!(w.terrain.get([916, 35, -1444]), GRAVEL);
    assert!(!exa_simulation::overlaps_grid(start, &w.terrain));
    if let Ok(key) = std::env::var("EXA_VILLAGE_FIXTURE") {
        assert!(!key.is_empty() && key.bytes().all(|c| c.is_ascii_digit()));
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/village-{key}"));
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(
            dir.join("client.uuid"),
            uuid::Uuid::from_bytes([1; 16]).to_string(),
        )
        .unwrap();
        w.save(&dir.join("world3d.bin")).unwrap();
    }

    // The corner between the kitchen counter, front and side walls has
    // three obstructions at head height. Re-sample using real R2 ticks.
    for column in [COLUMN, [59, -91], [58, -92]] {
        w.ensure_column(column).unwrap();
    }
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.position = [945.5, 36., -1456.5];
    assert!(!exa_simulation::overlaps_grid(
        p.character.body.position,
        &w.terrain
    ));
    for expected in [Shelter::Enclosed, Shelter::Open] {
        for _ in 0..TICKS_PER_SECOND {
            p.regulate(&w.terrain, w.clock, false);
        }
        assert_eq!(p.thermal_view().shelter, expected);
        if expected == Shelter::Enclosed {
            for y in 40..=42 {
                assert!(w.terrain.solid([945, y, -1457]));
                w.terrain.set([945, y, -1457], AIR);
            }
        }
    }
}

#[test]
fn partial_village_keeps_legacy_shop_floor_when_clinic_is_discovered() {
    let mut w = VoxelWorld::new(12345).unwrap();
    let shop = [57, -92];
    w.ensure_column(shop).unwrap();
    // Model an explored column from before the shop existed.
    for pos in [[926, 36, -1457], [926, 36, -1461]] {
        w.containers.remove(&pos).unwrap();
        w.terrain.set(pos, PLANK);
    }
    let dir = save_dir();
    let path = dir.path().join("world3d.bin");
    w.save(&path).unwrap();
    let mut w = VoxelWorld::load(&path).unwrap();
    w.ensure_column([57, -90]).unwrap();
    w.ensure_column(shop).unwrap();
    assert_eq!(w.containers[&[926, 36, -1435]].items[0].item_id, BANDAGE);
    for pos in [[926, 36, -1457], [926, 36, -1461]] {
        assert_eq!(w.terrain.get(pos), PLANK);
        assert!(!w.containers.contains_key(&pos));
    }
}

fn open(w: &mut VoxelWorld, id: u32) {
    w.container_command(
        id,
        ContainerCommand::Open {
            position: CHEST_POS,
        },
    );
    assert_eq!(w.players[&id].actions.open_container, Some(CHEST_POS));
}

fn take(w: &VoxelWorld, id: u32) -> ContainerCommand {
    let c = &w.containers[&CHEST_POS];
    ContainerCommand::Transfer {
        position: CHEST_POS,
        revision: c.revision,
        inventory_revision: w.players[&id].character.inventory.revision,
        slot: 0,
        target: None,
        quantity: c.items[0].quantity,
        deposit: false,
    }
}

#[test]
fn streaming_and_teleport_match_preview_and_reject_archived_uuid_collision_atomically() {
    let dir = save_dir();
    let path = dir.path().join("world3d.bin");
    let mut w = VoxelWorld::new(12345).unwrap();
    let (tx, _rx) = mpsc::channel(128);
    w.register_player(1, tx).unwrap();
    w.players.get_mut(&1).unwrap().character.body.position = FEET;
    w.warm_region(column_at(w.players[&1].character.body.position));
    w.stream_chunks();
    assert_eq!(w.terrain.get(CHEST_POS), CHEST);
    let c = &w.containers[&CHEST_POS];
    let tool = c.items[0].clone();
    assert_eq!(tool.instance.unwrap().durability, 15);
    let mut other = VoxelWorld::new(12345).unwrap();
    let (tx, _rx) = mpsc::channel(128);
    other.register_player(1, tx).unwrap();
    other.chat(1, "/tp 945.5 36 -1458.5".into()).unwrap();
    other.finish_travel();
    assert_eq!(other.players[&1].character.body.position, FEET);
    assert_eq!(&other.containers[&CHEST_POS], c);

    let mut conflict = VoxelWorld::new(12345).unwrap();
    conflict.ground.items_for_test_mut()[0].item_id = tool.item_id;
    conflict.ground.items_for_test_mut()[0].instance = tool.instance;
    conflict.save(&path).unwrap();
    let mut conflict = VoxelWorld::load(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    let preview = terrain::build_column(12345, COLUMN).unwrap();
    assert_eq!(preview[1 + 16 * (11 + 16 * 36)], CHEST);
    assert!(!conflict.terrain.has_column(COLUMN));
    let terrain = conflict.terrain.clone();
    let chests = conflict.containers.clone();
    assert!(conflict
        .ensure_column(COLUMN)
        .unwrap_err()
        .to_string()
        .contains("tool"));
    assert_eq!(conflict.terrain, terrain);
    assert_eq!(conflict.containers, chests);
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn race_full_bag_loot_to_empty_save_reload_and_demolish() {
    let dir = save_dir();
    let path = dir.path().join("world3d.bin");
    let mut w = VoxelWorld::new(12345).unwrap();
    let (tx, _rx) = mpsc::channel(128);
    for id in 1..=2 {
        w.register_profile(id, [id as u8; 16], format!("p{id}"), tx.clone())
            .unwrap();
    }
    w.chat(1, "/tp 945.5 36 -1458.5".into()).unwrap();
    w.finish_travel();
    let mine = |w: &mut VoxelWorld| {
        w.edit_block(
            1,
            BlockEdit {
                target: CHEST_POS,
                expected: CHEST,
                yaw: 0.,
                pitch: -0.5,
                place: false,
                slot: 0,
                inventory_revision: w.players[&1].character.inventory.revision,
            },
        )
    };
    mine(&mut w);
    assert!(
        w.players[&1].actions.container_error.contains("取空"),
        "Missing empty container requirement"
    );
    w.players.get_mut(&2).unwrap().character.body.position = [946.5, 36., -1459.5];
    open(&mut w, 1);
    open(&mut w, 2);
    let original = w.containers[&CHEST_POS].clone();
    let tool = original.items[0].clone();
    let full = &mut w.players.get_mut(&2).unwrap().character.inventory;
    full.slots.fill(Some(InventoryEntry {
        item_id: "exa:stone".into(),
        quantity: 64,
        instance: None,
    }));
    let before = full.clone();
    let request = take(&w, 2);
    w.container_command(2, request.clone());
    assert_eq!(w.players[&2].character.inventory, before);
    assert_eq!(w.containers[&CHEST_POS], original);
    w.players
        .get_mut(&2)
        .unwrap()
        .character
        .inventory
        .slots
        .fill(None);
    w.container_command(1, take(&w, 1));
    w.container_command(2, request.clone());
    assert!(w.players[&2].character.inventory.is_empty());
    assert_eq!(w.players[&1].character.inventory.slots[0], Some(tool));
    while !w.containers[&CHEST_POS].items.is_empty() {
        let rev = w.containers[&CHEST_POS].revision;
        w.container_command(1, take(&w, 1));
        assert_eq!(w.containers[&CHEST_POS].revision, rev + 1);
    }
    let empty = w.containers[&CHEST_POS].clone();
    w.save(&path).unwrap();
    let mut w = VoxelWorld::load(&path).unwrap();
    w.ensure_column(COLUMN).unwrap();
    w.register_profile(2, [2; 16], "p2".into(), tx.clone())
        .unwrap();
    open(&mut w, 2);
    w.container_command(2, request);
    assert_eq!(w.containers[&CHEST_POS], empty);
    assert!(w.players[&2].character.inventory.is_empty());
    w.register_profile(1, [1; 16], "p1".into(), tx).unwrap();
    mine(&mut w);
    assert!(
        w.players[&1].actions.container_error.is_empty(),
        "{}",
        w.players[&1].actions.container_error
    );
    assert_eq!(w.terrain.get(CHEST_POS), AIR);
    assert!(w.players[&2].actions.open_container.is_none());
    w.save(&path).unwrap();
    let mut w = VoxelWorld::load(&path).unwrap();
    w.ensure_column(COLUMN).unwrap();
    assert!(!w.containers.contains_key(&CHEST_POS));
    assert_eq!(w.terrain.get(CHEST_POS), AIR);
}

#[test]
fn generated_tool_survives_hit_death_and_successor_with_same_identity() {
    let dir = save_dir();
    let path = dir.path().join("world3d.bin");
    let mut w = VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap();
    let (tx, _rx) = mpsc::channel(128);
    w.register_profile(1, [1; 16], "P".into(), tx.clone())
        .unwrap();
    w.players.get_mut(&1).unwrap().character.body.position = FEET;
    w.warm_region(column_at(w.players[&1].character.body.position));
    w.stream_chunks();
    open(&mut w, 1);
    let mut tool = w.containers[&CHEST_POS].items[0].clone();
    w.container_command(1, take(&w, 1));
    w.container_command(1, ContainerCommand::Close);
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    let index = bag
        .slots
        .iter()
        .position(|i| i.as_ref() == Some(&tool))
        .unwrap();
    bag.selected = index.try_into().unwrap();
    let npc = w.npcs.handles()[0];
    w.npcs
        .update(npc, |n| n.body.position = [945.5, 36., -1459.5]);
    w.tick = 100;
    w.action(
        1,
        PlayerInput {
            attack: true,
            ..Default::default()
        },
    );
    tool.instance.as_mut().unwrap().durability -= 1;
    assert_eq!(
        w.players[&1].character.inventory.slots[index].as_ref(),
        Some(&tool)
    );
    let p = w.players.get_mut(&1).unwrap();
    let generation = p.character.life.generation;
    p.hurt(injury::Damage::OutOfWorld);
    w.end_life(1);
    w.save(&path).unwrap();
    let mut w = VoxelWorld::load(&path).unwrap();
    w.register_profile(1, [1; 16], "P".into(), tx).unwrap();
    w.new_character(1, generation);
    assert!(!w.matches_life(1, generation));
    w.players.get_mut(&1).unwrap().character.body.position = FEET;
    assert!(w.collect_remains(1));
    assert_eq!(
        w.players[&1]
            .character
            .inventory
            .iter()
            .filter(|i| **i == tool)
            .count(),
        1
    );
    assert!(!w.containers[&CHEST_POS].items.contains(&tool));
    w.save(&path).unwrap();
}
