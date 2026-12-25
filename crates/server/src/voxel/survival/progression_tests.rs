use super::{tests::fixture, *};
use exa_model::progression::{Profession, Skill};
use std::fs;

fn directory() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r5-progression");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn manifest(path: &Path) -> Save {
    let bytes = fs::read(path).unwrap();
    assert_eq!(&bytes[..8], b"DNG3D001");
    rmp_serde::from_slice(&bytes[8..]).unwrap()
}

fn encode(save: &Save) -> Vec<u8> {
    let mut bytes = b"DNG3D001".to_vec();
    bytes.extend(rmp_serde::to_vec(save).unwrap());
    bytes
}

fn write_v26(path: &Path) -> Vec<u8> {
    let mut save = manifest(path);
    regions::v7_fixture(path, &save);
    save.version = 26;
    save.frontier = None;
    let a = save.survival.as_mut().unwrap();
    a.progression = None;
    let old = rmp_serde::to_vec(&(
        &a.lives,
        a.last_id,
        &a.columns,
        &a.bodies,
        &a.patches,
        &a.recovery,
        &a.thermal,
        &a.injuries,
        &a.deaths,
    ))
    .unwrap();
    assert_eq!(rmp_serde::to_vec(a).unwrap(), old);
    let bytes = encode(&save);
    assert_eq!(bytes[8], 0x9f);
    assert!(save.towns.as_ref().unwrap().roads.is_some());
    assert!(bytes.ends_with(&rmp_serde::to_vec(&save.towns).unwrap()));
    fs::write(path, &bytes).unwrap();
    bytes
}

fn login(w: &mut VoxelWorld, id: u32, uuid: u8) {
    let (tx, _rx) = mpsc::channel(64);
    w.register_profile(id, [uuid; 16], format!("renamed-{id}"), tx)
        .unwrap();
}

fn die(w: &mut VoxelWorld, id: u32) {
    w.players
        .get_mut(&id)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.end_life(id);
}

#[test]
fn exact_v26_preserves_lives_worn_tools_remains_and_all_backups() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let (mut w, _rx) = fixture();
    die(&mut w, 1);
    w.new_character(1, 1);
    let p = w.players.get_mut(&1).unwrap();
    p.hurt(injury::Damage::Enemy(GameMode::Survival));
    p.character.inventory.slots[0]
        .as_mut()
        .unwrap()
        .instance
        .as_mut()
        .unwrap()
        .durability = 13;
    p.character.inventory.slots[1] = None;
    let old_inventory = p.character.inventory.clone();
    w.tick();
    die(&mut w, 2);
    w.unregister_player(1);
    w.industry.ledger_for_test_mut().pump_work_j = 123.;
    w.save(&path).unwrap();
    let bytes = write_v26(&path);
    let mut copies = Vec::new();
    for ext in ["chunks", "players", "entities", "industry"] {
        let files = fs::read_dir(path.with_extension(ext)).unwrap();
        let before = copies.len();
        for entry in files {
            let file = entry.unwrap();
            copies.push((
                path.with_extension(format!("v26.bak.{ext}"))
                    .join(file.file_name()),
                fs::read(file.path()).unwrap(),
            ));
        }
        assert!(copies.len() > before);
    }
    let mut loaded = VoxelWorld::open_or_create(&path, GameMode::Sandbox).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(loaded.mode, GameMode::Survival);
    login(&mut loaded, 3, 1);
    login(&mut loaded, 4, 2);
    assert_eq!(loaded.players[&3].character.inventory, old_inventory);
    assert_eq!(
        loaded.players[&3].character.progression,
        Progression::new(2).unwrap()
    );
    assert!(loaded.awaiting_successor(4));
    assert_eq!(
        loaded.players[&4].character.progression,
        Progression::new(1).unwrap()
    );
    assert_eq!(loaded.survival.last_id, 2);
    loaded.checkpoint().unwrap();
    assert_eq!(manifest(&path).version, regions::WORLD_VERSION);
    assert_eq!(fs::read(path.with_extension("v26.bak")).unwrap(), bytes);
    for (copy, data) in copies {
        assert_eq!(fs::read(copy).unwrap(), data);
    }
    let mut reopened = VoxelWorld::load(&path).unwrap();
    assert_eq!(reopened.clock, w.clock);
    assert_eq!(reopened.terrain, w.terrain);
    assert_eq!(reopened.industry.ledger(), w.industry.ledger());
    assert!(reopened.npcs.is_empty());
    assert_eq!(
        rmp_serde::to_vec(&reopened.captured_survival()).unwrap(),
        rmp_serde::to_vec(&w.captured_survival()).unwrap()
    );
    login(&mut reopened, 5, 1);
    assert_eq!(reopened.players[&5].character.inventory, old_inventory);
}

#[test]
fn v26_backup_failure_leaves_checkpoint_intact() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let (w, _rx) = fixture();
    w.save(&path).unwrap();
    let bytes = write_v26(&path);
    // Force failure after the first three side archives have been copied.
    let blocker = path.with_extension("v26.bak.industry");
    fs::write(&blocker, b"reserved").unwrap();
    assert!(VoxelWorld::open_or_create(&path, GameMode::Sandbox).is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::read(blocker).unwrap(), b"reserved");
    VoxelWorld::load(&path).unwrap();
    assert_eq!(fs::read(path.with_extension("v26.1.bak")).unwrap(), bytes);
}

#[test]
fn online_and_offline_progression_resets_only_on_successful_succession() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let (mut w, _rx) = fixture();
    let p = w.players.get_mut(&1).unwrap();
    let starter = p.character.inventory.clone();
    assert!(p
        .character
        .progression
        .select_profession(Profession::Carpenter));
    assert!(p.character.progression.practice(Skill::FirstAid, 8));
    assert!(p.character.progression.practice(Skill::Mechanics, 7));
    let alice = p.character.progression.clone();
    assert!(!p.character.progression.select_profession(Profession::Medic));
    assert_eq!(p.character.inventory, starter);
    let p = w.players.get_mut(&2).unwrap();
    assert!(p.character.progression.select_profession(Profession::Medic));
    assert!(p.character.progression.practice(Skill::Carpentry, 4));
    let bob = p.character.progression.clone();
    w.unregister_player(2);
    login(&mut w, 3, 2);
    assert_eq!(w.players[&3].character.progression, bob);
    w.unregister_player(3);
    w.save(&path).unwrap();
    let mut w = VoxelWorld::load(&path).unwrap();
    login(&mut w, 4, 1);
    assert_eq!(w.players[&4].character.progression, alice);
    assert_eq!(w.players[&4].character.inventory, starter);
    assert!(!w
        .players
        .get_mut(&4)
        .unwrap()
        .character
        .progression
        .select_profession(Profession::Mechanic));
    die(&mut w, 4);
    w.unregister_player(4);
    w.save(&path).unwrap();
    let mut w = VoxelWorld::load(&path).unwrap();
    login(&mut w, 5, 1);
    login(&mut w, 6, 2);
    let sites = std::mem::take(&mut w.spawn_sites);
    w.new_character(5, 1);
    w.spawn_sites = sites;
    w.new_character(5, 2);
    assert!(w.awaiting_successor(5));
    assert_eq!(w.players[&5].character.progression, alice);
    assert!(w.players[&5].character.inventory.is_empty());
    w.new_character(5, 1);
    let p = w.players.get_mut(&5).unwrap();
    assert_eq!(p.character.progression, Progression::new(2).unwrap());
    let next = p.character.inventory.clone();
    assert_eq!(next.len(), 4);
    assert_ne!(next, starter);
    assert!(p
        .character
        .progression
        .select_profession(Profession::Mechanic));
    let second = p.character.progression.clone();
    w.new_character(5, 1);
    assert_eq!(w.players[&5].character.inventory, next);
    assert_eq!(w.players[&5].character.progression, second);
    assert_eq!(w.players[&6].character.progression, bob);
    w.save(&path).unwrap();
    let reopened = VoxelWorld::load(&path).unwrap();
    let records = reopened.survival.progression.unwrap();
    assert_eq!(records, Profiles::from([([1; 16], second), ([2; 16], bob)]));
}

fn rejected(path: &Path, bytes: &[u8]) -> String {
    fs::write(path, bytes).unwrap();
    let err = VoxelWorld::open_or_create(path, GameMode::Sandbox)
        .err()
        .expect("bad save accepted");
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert!(!path.with_extension("v26.bak").exists());
    format!("{err:#}")
}

#[test]
fn empty_survival_requires_a_map_and_sandbox_rejects_survival() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = VoxelWorld::fixture(1);
    w.mode = GameMode::Survival;
    w.save(&path).unwrap();
    let mut save = manifest(&path);
    let a = save.survival.as_mut().unwrap();
    assert_eq!(a.progression, Some(Profiles::new()));
    assert_eq!(rmp_serde::to_vec(a).unwrap()[0], 0x9a);
    let mut loaded = VoxelWorld::load(&path).unwrap();
    login(&mut loaded, 1, 1);
    assert_eq!(
        loaded.players[&1].character.progression,
        Progression::new(1).unwrap()
    );
    save.survival.as_mut().unwrap().progression = None;
    rejected(&path, &encode(&save));

    let sandbox = dir.path().join("sandbox.bin");
    let mut w = VoxelWorld::fixture(1);
    login(&mut w, 1, 1);
    w.save(&sandbox).unwrap();
    let mut save = manifest(&sandbox);
    assert!(save.survival.is_none());
    assert_eq!(VoxelWorld::load(&sandbox).unwrap().mode, GameMode::Sandbox);
    save.survival = loaded.captured_survival();
    rejected(&sandbox, &encode(&save));
}

#[test]
fn bad_progression_never_loads_or_replaces_committed_facts() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let (mut w, _rx) = fixture();
    w.unregister_player(2);
    w.save(&path).unwrap();
    let original = fs::read(&path).unwrap();
    w.players.get_mut(&1).unwrap().character.progression = Progression::new(2).unwrap();
    assert!(w.save(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
    w.players.get_mut(&1).unwrap().character.progression = Progression::new(1).unwrap();
    w.survival.progression.as_mut().unwrap().clear();
    assert!(w.save(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), original);

    let mut save = manifest(&path);
    let (ip, current) = regions::v7_fixture(&path, &save);
    save.version = 26;
    save.frontier = None;
    assert!(rejected(&path, &encode(&save)).contains("unexpected progression"));
    fs::write(ip, current).unwrap();
    save = rmp_serde::from_slice(&original[8..]).unwrap();
    let a = save.survival.as_ref().unwrap();
    let records = a.progression.as_ref().unwrap();
    let map = rmp_serde::to_vec(records).unwrap();
    let mut towns = rmp_serde::to_vec(&save.towns).unwrap();
    towns.extend(rmp_serde::to_vec(&save.frontier).unwrap());
    let prefix = original
        .strip_suffix(&towns[..])
        .unwrap()
        .strip_suffix(&map[..])
        .unwrap();
    let replace = |raw: &[u8]| rejected(&path, &[prefix, raw, &towns].concat());
    replace(&[0xc0]); // explicit nil
    replace(&[0x90]); // sequence instead of map
    let mut duplicate = map.clone();
    assert_eq!(duplicate[0], 0x82);
    duplicate[0] = 0x83;
    duplicate.extend(rmp_serde::to_vec(&[1u8; 16]).unwrap());
    duplicate.extend(rmp_serde::to_vec(&records[&[1; 16]]).unwrap());
    assert!(replace(&duplicate).contains("duplicate profile UUID"));
    for (generation, profession, experience) in [
        (0, None, [0, 0, 0]),
        (2, None, [0, 0, 0]),
        (1, None, [0, 61, 0]),
        (1, Some("medic"), [10, 0, 0]),
        (1, Some("unknown"), [10, 10, 10]),
    ] {
        let wire = Profiles::from([
            ([1; 16], (generation, profession, experience)),
            ([2; 16], (1, None, [0; 3])),
        ]);
        replace(&rmp_serde::to_vec(&wire).unwrap());
    }
    let mut bad = records.clone();
    bad.remove(&[1; 16]);
    replace(&rmp_serde::to_vec(&bad).unwrap());
    bad.insert([3; 16], Progression::new(1).unwrap());
    replace(&rmp_serde::to_vec(&bad).unwrap());
    bad.insert([1; 16], Progression::new(1).unwrap());
    replace(&rmp_serde::to_vec(&bad).unwrap());
    save.survival.as_mut().unwrap().progression = None;
    assert!(rejected(&path, &encode(&save)).contains("missing progression"));
}

#[test]
fn craft_items_roundtrip_in_v27_but_fail_in_every_v26_owner() {
    let dir = directory();
    for (owner, id) in [
        "exa:craft/stone_knife",
        "exa:craft/cloth",
        "exa:craft/stone_hammer",
        "exa:craft/scrap",
    ]
    .into_iter()
    .enumerate()
    {
        let path = dir.path().join(format!("world-{owner}.bin"));
        let (mut w, _rx) = fixture();
        let item = InventoryEntry {
            item_id: id.into(),
            quantity: 1,
            instance: w
                .registry
                .get(id)
                .unwrap()
                .durability_max
                .map(|max| ItemInstance {
                    uuid: [55; 16],
                    durability: max - 3,
                }),
        };
        let chest = [26, 7, 30];
        match owner {
            0 => w.players.get_mut(&1).unwrap().character.inventory.slots[3] = Some(item.clone()),
            1 => w.containers.get_mut(&chest).unwrap().items = vec![item.clone()],
            2 => {
                w.ground.items_for_test_mut()[0].item_id = id.into();
                w.ground.items_for_test_mut()[0].instance = item.instance;
            }
            _ => {
                w.players.get_mut(&2).unwrap().character.inventory.slots[3] = Some(item.clone());
                die(&mut w, 2);
            }
        }
        w.save(&path).unwrap();
        let mut save = manifest(&path);
        regions::v7_fixture(&path, &save);
        save.version = 27;
        save.frontier = None;
        fs::write(&path, encode(&save)).unwrap();
        let mut loaded = VoxelWorld::load(&path).unwrap();
        login(&mut loaded, 3, 1);
        assert_eq!(
            loaded.players[&3].character.inventory,
            w.players[&1].character.inventory
        );
        assert_eq!(loaded.containers, w.containers);
        assert_eq!(
            loaded.ground.items_for_test().clone(),
            w.ground.items_for_test().clone()
        );
        assert_eq!(
            rmp_serde::to_vec(&loaded.survival.columns).unwrap(),
            rmp_serde::to_vec(&w.survival.columns).unwrap()
        );
        loaded.save(&path).unwrap();
        assert_eq!(manifest(&path).version, regions::WORLD_VERSION);
        let bytes = write_v26(&path);
        assert!(
            rejected(&path, &bytes).contains("unexpected crafting item"),
            "{id}"
        );
    }
}

#[test]
fn old_names_and_legacy_keys_never_grant_craft_resources() {
    let dir = directory();
    let path = dir.path().join("old.bin");
    let mut w = VoxelWorld::fixture(1);
    let knife = "exa:craft/stone_knife";
    let key = crate::items::archive_key(
        knife,
        Some(ItemInstance {
            uuid: [42; 16],
            durability: 12,
        }),
    );
    w.ground.items_for_test_mut()[0].item_id = knife.into();
    assert!(w.restore_item_ids(17).is_err());
    w.ground.items_for_test_mut()[0].item_id = key.clone();
    w.containers.get_mut(&[26, 7, 30]).unwrap().items = [knife, "石刀", "exa:craft/cloth", "布料"]
        .into_iter()
        .map(|name| InventoryEntry {
            item_id: name.into(),
            quantity: 1,
            instance: None,
        })
        .collect();
    w.restore_item_ids(16).unwrap();
    w.save(&path).unwrap();
    let loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(
        loaded.ground.items_for_test().clone()[0].item_id,
        format!("legacy:{key}")
    );
    assert!(loaded.ground.items_for_test()[0].instance.is_none());
    for (item, name) in
        loaded.containers[&[26, 7, 30]]
            .items
            .iter()
            .zip([knife, "石刀", "exa:craft/cloth", "布料"])
    {
        assert_eq!(item.item_id, format!("legacy:{name}"));
        assert!(loaded.registry.get(&item.item_id).is_none());
    }
}
