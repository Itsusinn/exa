use super::*;

#[test]
fn v29_resident_blocks_the_preferred_door_in_a_negative_column() {
    use survivors::{roster::External, FirstExploration};

    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = world();
    let _rx = login(&mut w, 1, A);
    let column = [-3, -10];
    let [x, z] = column.map(|v| v * CHUNK_EDGE);
    let mut staged = Grid::unknown();
    for y in (0..WORLD_HEIGHT).step_by(16) {
        assert!(staged.apply_chunk([x, y, z], &[AIR; 4096]));
    }
    for i in x..x + 16 {
        for j in z..z + 16 {
            staged.set([i, 31, j], PLANK);
            staged.set([i, 36, j], BASALT);
        }
    }
    let position = [x + 8, 32, z + 8];
    staged.set(
        position,
        FurnitureKind::MedicalCabinet.block(FurnitureFacing::PosZ),
    );
    let anchor = ContainerSnapshot {
        position,
        revision: 0,
        items: vec![],
    };
    let plan = FirstExploration {
        mode: w.mode,
        seed: w.world_seed,
        column,
        known: &w.terrain,
        staged: &staged,
        generated: std::slice::from_ref(&anchor),
        spawn: w.spawn_sites.first().copied(),
        zombie: None,
    };
    let site = plan.candidates()[0];
    w.frontier
        .roster
        .as_mut()
        .unwrap()
        .create(
            &plan,
            site.identity(),
            w.clock,
            External {
                other_entities: 0,
                taken: &|_, _| false,
                occupied: &|_| false,
            },
        )
        .unwrap();
    w.terrain.blocks.extend(staged.blocks);
    w.containers.insert(position, anchor);
    w.towns = terrain::towns::Towns::new(w.world_seed, w.terrain.columns()).unwrap();

    let [px, py, pz] = site.position();
    // Keep the car on the side away from the furniture.
    let (dx, yaw) = if px < position[0] as f32 + 0.5 {
        (-1.05, 0.)
    } else {
        (1.05, std::f32::consts::PI)
    };
    let id = car(&mut w, [px + dx, py, pz], yaw);
    board(&mut w, id, 1);
    let pose = w.frontier.fleet.get(id).unwrap().state.pose;
    let empty = exa_simulation::vehicle::Neighborhood {
        map: &w.terrain,
        actors: &[],
        vehicles: &[],
    };
    assert!(distance(empty.exit(pose).unwrap(), site.position()) < 0.001);
    let frame = w.snapshot_for(&path).unwrap();
    let feet = projected(&frame, A);
    assert_eq!(feet, exit(&w, 1).unwrap());
    assert!(distance(feet, site.position()) > 2.);
    frame.write().unwrap();
    let mut loaded = VoxelWorld::load(&path).unwrap();
    let _rx = login(&mut loaded, 2, A);
    assert_eq!(loaded.players[&2].character.body.position, feet);
}

#[test]
fn v29_vehicle_order_reserves_negative_seam_for_both_login_orders() {
    // The preferred faces coincide or miss each other by 80 cm. In the
    // latter case collision alone would accept both but login would not.
    for gap in [0., 0.8] {
        let dir = directory();
        let path = dir.path().join("world.bin");
        let mut w = world();
        for x in [-32, -16] {
            for y in (0..WORLD_HEIGHT).step_by(16) {
                let mut section = [AIR; 4096];
                if y == 0 {
                    section[6 * 256..7 * 256].fill(GRAVEL);
                }
                assert!(w.terrain.apply_chunk([x, y, -16], &section));
            }
        }
        w.towns = terrain::towns::Towns::new(w.world_seed, w.terrain.columns()).unwrap();
        let _a = login(&mut w, 1, A);
        let _b = login(&mut w, 9, B);
        let left = car(&mut w, [-17.05, 7., -8.], 0.);
        let right = car(&mut w, [-14.95 + gap, 7., -8.], std::f32::consts::PI);
        board(&mut w, right, 1);
        board(&mut w, left, 9);
        let first = exit(&w, 9).unwrap();
        let other = exit(&w, 1).unwrap();
        assert!((distance(first, other) - gap).abs() < 0.001);
        let expected = w.frontier_snapshot().unwrap();
        let frame = w.snapshot_for(&path).unwrap();
        let second = projected(&frame, A);
        assert_eq!(projected(&frame, B), first);
        assert_eq!(frame.walking, [first, second]);
        assert!(second[0] > -14.95 + gap && distance(first, second) > 1.);
        assert_eq!(frame.walking, w.snapshot_for(&path).unwrap().walking);
        frame.write().unwrap();
        for order in [[A, B], [B, A]] {
            let mut loaded = VoxelWorld::load(&path).unwrap();
            assert_eq!(loaded.frontier_snapshot().unwrap(), expected);
            loaded.spawn_sites.clear();
            for (id, uuid) in [6, 7].into_iter().zip(order) {
                let _rx = login(&mut loaded, id, uuid);
                assert_eq!(
                    loaded.players[&id].character.body.position,
                    if uuid == A { second } else { first }
                );
            }
        }
    }
}

#[test]
fn v29_live_guest_and_zombie_exclude_close_but_nonintersecting_exits() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = seated();
    let first = exit(&w, 1).unwrap();
    let (tx, _rx) = mpsc::channel(32);
    w.register_player(2, tx).unwrap();
    let guest = [first[0] + 0.8, first[1], first[2]];
    w.players.get_mut(&2).unwrap().character.body.position = guest;
    assert_eq!(exit(&w, 1), Ok(first));
    let opposite = projected(&w.snapshot_for(&path).unwrap(), A);
    assert!(opposite[0] < PARK[0]);
    w.spawn_test_npc(3, [opposite[0] - 0.8, opposite[1], opposite[2]]);
    w.spawn_sites.clear();
    let frame = w.snapshot_for(&path).unwrap();
    let end = projected(&frame, A);
    assert!(end[2] < PARK[2]);
    assert_eq!(frame.walking, [guest, end]);
    assert_eq!(frame.players.players.len(), 1);
    frame.write().unwrap();
    let mut loaded = VoxelWorld::load(&path).unwrap();
    let _rx = login(&mut loaded, 4, A);
    assert_eq!(loaded.players[&4].character.body.position, end);
}

#[test]
fn v29_no_exits_rechecks_spawn_terrain_live_bodies_and_earlier_reservations() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = seated();
    let _rx = login(&mut w, 2, B);
    let second = car(&mut w, [33.5, 7., 36.5], 0.);
    board(&mut w, second, 2);
    block_exits(&mut w, 1);
    block_exits(&mut w, 2);
    let occupied = [28.5, 7., 32.5];
    let a = [29.5, 7., 34.5];
    let b = [31.5, 7., 34.5];
    w.spawn_test_npc(99, occupied);
    // First site is the legacy pool, second sits under an occupied car.
    w.spawn_sites = vec![[41.5, 7., 36.5], PARK, occupied, a, [30.5, 7., 34.5], b];
    let frame = w.snapshot_for(&path).unwrap();
    assert_eq!(frame.walking, [a, b]);
    assert_eq!(projected(&frame, A), a);
    assert_eq!(projected(&frame, B), b);
    assert_eq!(exit(&w, 1), Err(Blocked::NoExit));
    assert_eq!(exit(&w, 2), Err(Blocked::NoExit));
    frame.write().unwrap();
    let mut loaded = VoxelWorld::load(&path).unwrap();
    let _b = login(&mut loaded, 7, B);
    let _a = login(&mut loaded, 8, A);
    assert_eq!(loaded.players[&7].character.body.position, b);
    assert_eq!(loaded.players[&8].character.body.position, a);
}
