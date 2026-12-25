use super::*;

#[test]
fn first_login_and_successor_receive_distinct_registered_tools() {
    let mut world = VoxelWorld::fixture(1);
    world.mode = GameMode::Survival;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r5-tool-tests");
    std::fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = dir.path().join("world.bin");
    let (tx, _rx) = mpsc::channel(32);
    world
        .register_profile(1, [1; 16], "One".into(), tx.clone())
        .unwrap();
    world
        .register_profile(2, [2; 16], "Two".into(), tx)
        .unwrap();
    let first = world.players[&1].character.inventory.slots[0]
        .as_ref()
        .unwrap()
        .instance
        .unwrap()
        .uuid;
    let second = world.players[&2].character.inventory.slots[0]
        .as_ref()
        .unwrap()
        .instance
        .unwrap()
        .uuid;
    assert_ne!(first, second);
    assert!(world.restored_instances.contains(&first));
    assert!(world.restored_instances.contains(&second));

    world.unregister_player(2);
    world.save(&path).unwrap();
    let mut world = VoxelWorld::load(&path).unwrap();
    assert!(world.restored_instances.contains(&first));
    assert!(world.restored_instances.contains(&second));
    let (_, offline_inventory) = world.saved_players[&[2; 16]].restore().unwrap();
    assert_eq!(
        offline_inventory.slots[0]
            .as_ref()
            .unwrap()
            .instance
            .unwrap()
            .uuid,
        second
    );
    assert!(world
        .restored_instances
        .allocate_tool_uuids_with(1, || second)
        .is_err());
    assert_eq!(
        world.saved_players[&[2; 16]].restore().unwrap().1.slots[0]
            .as_ref()
            .unwrap()
            .instance
            .unwrap()
            .uuid,
        second
    );
    let (tx, _rx) = mpsc::channel(32);
    world
        .register_profile(3, [2; 16], "Two after restart".into(), tx)
        .unwrap();
    let reconnected = world.players[&3].character.inventory.slots[0]
        .as_ref()
        .unwrap()
        .instance
        .unwrap()
        .uuid;
    assert_eq!(reconnected, second);
    assert_ne!(reconnected, first);
    let (tx, _rx) = mpsc::channel(32);
    world
        .register_profile(4, [1; 16], "One after restart".into(), tx)
        .unwrap();

    world
        .players
        .get_mut(&4)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    world.end_life(4);
    world.new_character(4, 1);
    let successor = world.players[&4].character.inventory.slots[0]
        .as_ref()
        .unwrap()
        .instance
        .unwrap()
        .uuid;
    assert_ne!(successor, first);
    assert_ne!(successor, second);
    assert!(world.restored_instances.contains(&successor));
}
