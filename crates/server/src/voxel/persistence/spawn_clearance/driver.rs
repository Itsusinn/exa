use super::*;
use exa_model::vehicle::VehicleSlot;
use exa_simulation::vehicle::{Blocked, VehiclePose};
use fleet::{Change, VehicleId};

const PARK: [f32; 3] = [40.5, 7., 30.5];
const TOOL: [u8; 16] = [56; 16];

fn change(w: &mut VoxelWorld, id: VehicleId, change: Change) {
    let fleet = &mut w.frontier.fleet;
    let revision = fleet.get(id).unwrap().revision;
    fleet
        .replace(id, revision, change, &w.terrain, &[])
        .unwrap();
}

fn board(w: &mut VoxelWorld) -> VehicleId {
    let pose = VehiclePose::new(PARK, 0.).unwrap();
    let id = w.frontier.fleet.create(pose, &w.terrain, &[]).unwrap();
    let car = w.frontier.fleet.get(id).unwrap();
    let mut assembly = car.assembly;
    for slot in VehicleSlot::ALL {
        assembly
            .install(car.service_context(), slot, slot.part())
            .unwrap();
    }
    change(w, id, Change::Service(assembly));
    let item = InventoryEntry {
        item_id: "exa:craft/stone_knife".into(),
        instance: Some(ItemInstance {
            uuid: TOOL,
            durability: 17,
        }),
        quantity: 1,
    };
    change(w, id, Change::Deposit { slot: 8, item });
    change(w, id, Change::Board(1));
    w.players.get_mut(&1).unwrap().character.body.position = pose.driver_feet();
    id
}

#[test]
fn occupied_pose_blocks_headroom_but_stale_walking_position_is_free() {
    let mut w = world(GameMode::Survival);
    let _driver = login(&mut w, 1, A).unwrap();
    let _peer = login(&mut w, 2, B).unwrap();
    let above = [PARK[0], PARK[1] + 1.5, PARK[2]];
    w.players.get_mut(&2).unwrap().character.body.position = above;
    w.unregister_player(2);
    let id = board(&mut w);
    let pose = w.frontier.fleet.get(id).unwrap().state.pose;
    assert!(!pose.bounds().overlaps(&survivors::actor_bounds(above)));
    assert_vertical_overlap(pose.driver_feet(), above);
    assert!(w.frontier_occupied(above));
    // Simulate an outdated pedestrian snapshot while the seat is authoritative.
    w.players.get_mut(&1).unwrap().character.body.position = HOME;
    let _back = login(&mut w, 3, B).unwrap();
    assert_eq!(w.players[&3].character.body.position, HOME);
    assert_eq!(w.frontier.fleet.get(id).unwrap().driver, Some(1));
}

fn close_doors(w: &mut VoxelWorld, id: VehicleId) {
    let pose = w.frontier.fleet.get(id).unwrap().state.pose;
    let exit = |world: &VoxelWorld| {
        world
            .vehicle_neighbors(PARK, 1, Some(id))
            .unwrap()
            .view(&world.terrain)
            .exit(pose)
    };
    for i in 10..14 {
        let feet = exit(w).unwrap();
        w.spawn_test_npc(i, feet);
    }
    assert_eq!(exit(w), Err(Blocked::NoExit));
}

#[test]
fn trapped_driver_reopens_v29_and_cannot_rejoin_inside_a_sleeping_zombie() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c3b2v-validation/worlds");
    std::fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = dir.path().join("world.bin");
    let mut w = world(GameMode::Survival);
    let _driver = login(&mut w, 1, A).unwrap();
    let id = board(&mut w);
    let p = w.players.get_mut(&1).unwrap();
    p.character.hp = 78;
    p.character.inventory.selected = 8;
    let life = p.character.life;
    let seat = p.character.body.position;
    let mut expected = p.saved_data(A).unwrap();
    expected.on_ground = false;
    assert!(!expected.inventory.is_empty());

    // Keep just one sky-exposed site, even after the loader rebuilds the list.
    for x in 0..64 {
        for z in 0..64 {
            if [x, z] != [28, 32] {
                w.terrain.set([x, 80, z], WOOD);
            }
        }
    }
    w.spawn_sites = terrain::spawn_sites(&w.terrain);
    assert_eq!(w.spawn_sites, [HOME]);
    close_doors(&mut w, id);
    w.spawn_test_npc(90, ABOVE);
    assert_vertical_overlap(HOME, ABOVE);
    let mut parked = w.frontier_snapshot().unwrap();
    parked.fleet.vehicles[0].revision += 1;
    w.unregister_player(1);
    assert_eq!(w.player_count(), 0);
    assert_eq!(w.saved_players[&A], expected);
    assert_eq!(w.frontier_snapshot().unwrap(), parked);
    w.save(&path).unwrap();
    assert!(std::fs::read(&path)
        .unwrap()
        .starts_with(b"DNG3D001\xdc\x00\x10\x1d"));

    let mut loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(loaded.spawn_sites, [HOME]);
    assert!(loaded.frontier_occupied(seat));
    assert_eq!(loaded.frontier.fleet.get(id).unwrap().driver, None);
    assert_eq!(loaded.frontier.fleet.tool_owner(&TOOL), Some(id));
    assert_eq!(loaded.frontier_snapshot().unwrap(), parked);
    let (blocker, position) = loaded
        .npcs
        .nearby(HOME, 1.)
        .map(|(h, n)| (h, n.body.position))
        .next()
        .unwrap();
    assert_eq!(position, ABOVE);
    reject(&mut loaded, 2, A);
    assert_eq!(loaded.saved_players[&A], expected);
    assert_eq!(loaded.survival.lives[&A], life);
    loaded.npcs.despawn(blocker);
    let _back = login(&mut loaded, 3, A).unwrap();
    expected.pos = HOME.map(f64::from);
    expected.on_ground = true;
    assert_eq!(loaded.players[&3].saved_data(A).unwrap(), expected);
    assert_eq!(loaded.players[&3].character.life, life);
    assert_eq!(loaded.frontier_snapshot().unwrap(), parked);
}
