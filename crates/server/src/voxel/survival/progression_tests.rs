use super::{tests::fixture, *};
use exa_model::progression::{Profession, Skill};
use std::fs;

fn directory() -> tempfile::TempDir {
    crate::test_dir("r5-progression")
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

// MessagePack maps can repeat a key even though the in-memory BTreeMaps cannot.
#[test]
fn every_survival_map_rejects_a_repeated_key_before_loading() {
    use serde::de::IgnoredAny;
    use std::io::Cursor;

    let dir = directory();
    let path = dir.path().join("world.bin");
    let (mut world, _rx) = fixture();
    die(&mut world, 2);
    world.survival.patches.insert([-1, 2], world.clock);
    world.save(&path).unwrap();
    let bytes = fs::read(&path).unwrap();
    let archive = manifest(&path).survival.unwrap();
    let encoded = rmp_serde::to_vec(&archive).unwrap();
    assert_eq!(encoded[0], 0x9a);
    let start = bytes
        .windows(encoded.len())
        .position(|s| s == encoded)
        .unwrap();
    let mut cursor = Cursor::new(bytes.as_slice());
    cursor.set_position((start + 1) as u64);
    let mut accepted = Vec::new();
    for field in [
        "lives",
        "last_id",
        "columns",
        "bodies",
        "patches",
        "recovery",
        "thermal",
        "injuries",
        "deaths",
        "progression",
    ] {
        let begin = cursor.position() as usize;
        rmp_serde::from_read::<_, IgnoredAny>(&mut cursor).unwrap();
        if field == "last_id" {
            continue;
        }
        assert!((0x81..0x8f).contains(&bytes[begin]), "{field}");
        let mut entry = Cursor::new(&bytes[begin + 1..]);
        for _ in 0..2 {
            rmp_serde::from_read::<_, IgnoredAny>(&mut entry).unwrap();
        }
        let pair = &bytes[begin + 1..][..entry.position() as usize];
        let corrupt = [
            &bytes[..begin],
            &[bytes[begin] + 1],
            pair,
            &bytes[begin + 1..],
        ]
        .concat();
        fs::write(&path, &corrupt).unwrap();
        let before = crate::archive_io::snapshot_files(dir.path());
        match VoxelWorld::open_or_create(&path, GameMode::Sandbox) {
            Ok(_) => accepted.push(field),
            Err(error) => assert!(
                format!("{error:#}").contains("duplicate"),
                "{field}: {error:#}"
            ),
        }
        assert_eq!(
            crate::archive_io::snapshot_files(dir.path()),
            before,
            "{field}"
        );
    }
    assert!(
        accepted.is_empty(),
        "accepted duplicate keys in {accepted:?}"
    );
    fs::write(&path, &bytes).unwrap();
    VoxelWorld::load(&path).unwrap();
    assert_eq!(fs::read(path).unwrap(), bytes);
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

    let save = manifest(&path);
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
    // Omit the final profile map entirely, independently of the explicit nil case.
    let mut shortened = prefix.to_vec();
    let start = shortened.len() + map.len() - rmp_serde::to_vec(a).unwrap().len();
    assert_eq!(shortened[start], 0x9a);
    shortened[start] = 0x99;
    shortened.extend(towns);
    assert!(rejected(&path, &shortened).contains("decode 3D world"));
}

#[test]
fn craft_items_roundtrip_every_owner_in_current_world() {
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
    }
}
