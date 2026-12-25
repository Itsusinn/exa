use super::*;

#[test]
fn v29_disconnect_avoids_resident_and_keeps_the_pending_delivery() {
    use exa_model::relief::Character;
    use survivors::roster::Action;
    use survivors::{roster::External, FirstExploration};

    let dir = scratch();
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
    let owner = Character::new(A, 1).unwrap();
    let roster = w.frontier.roster.as_mut().unwrap();
    let panel = roster
        .panel(w.clock, site.identity().network_id, owner)
        .unwrap();
    let claim = roster
        .prepare(w.clock, owner, panel, Action::Accept(1))
        .unwrap();
    roster.commit(w.clock, owner, claim).unwrap();
    assert_eq!(roster.pending(owner).count(), 1);
    let before = w.frontier_snapshot().unwrap().roster;
    let feet = exit(&w, 1).unwrap();
    assert!(distance(feet, site.position()) > 2.);
    w.unregister_player(1);
    assert_eq!(w.saved_players[&A].pos, feet.map(f64::from));
    assert_eq!(w.frontier_snapshot().unwrap().roster, before);
    let mut restored = save_reopen(&w, &path);
    let _new = login(&mut restored, 2, A);
    assert_eq!(restored.players[&2].character.body.position, feet);
    assert_eq!(
        restored
            .frontier
            .roster
            .as_ref()
            .unwrap()
            .pending(owner)
            .count(),
        1
    );
    assert_eq!(restored.frontier_snapshot().unwrap().roster, before);
}

#[test]
fn v29_disconnect_skips_close_walker_and_zombie_without_moving_them() {
    let dir = scratch();
    let path = dir.path().join("near.bin");
    let mut w = seated();
    let _peer = login(&mut w, 2, B);
    let first = exit(&w, 1).unwrap();
    let walker = [first[0] + 0.8, first[1], first[2]];
    w.players.get_mut(&2).unwrap().character.body.position = walker;
    let untouched = profile(&w, 2);
    assert_eq!(exit(&w, 1).unwrap(), first);
    let opposite = projected(&w.snapshot_for(&path).unwrap(), A);
    assert!(opposite[0] < PARK[0]);
    w.spawn_test_npc(20, [opposite[0] - 0.8, opposite[1], opposite[2]]);
    let entities = w.captured_entities().unwrap();
    w.spawn_sites.clear();
    let third = projected(&w.snapshot_for(&path).unwrap(), A);
    assert!(third[2] < PARK[2]);
    w.unregister_player(1);
    assert_eq!(w.saved_players[&A].pos, third.map(f64::from));
    assert_eq!(profile(&w, 2), untouched);
    assert_eq!(w.captured_entities().unwrap(), entities);
    assert_eq!(w.snapshot_for(&path).unwrap().walking, [walker]);
    let mut restored = save_reopen(&w, &path);
    let _peer = login(&mut restored, 3, B);
    let _new = login(&mut restored, 4, A);
    assert_eq!(restored.players[&4].character.body.position, third);
}

#[test]
fn v29_disconnect_blocked_doors_skip_water_car_and_sleeping_body_at_spawn() {
    let dir = scratch();
    let mut w = seated();
    block_exits(&mut w, 1);
    let first = terrain::standing_position(&w.terrain, 0, 30).unwrap();
    let above = [first[0], first[1] + 1.2, first[2]];
    let safe = terrain::standing_position(&w.terrain, 0, 34).unwrap();
    w.spawn_test_npc(99, above);
    assert!(distance(above, w.players[&1].character.body.position) > 32.);
    assert!(survivors::actor_bounds(above).overlaps(&survivors::actor_bounds(first)));
    w.spawn_sites = vec![[41.5, 7., 36.5], PARK, first, safe];
    assert!(distance(above, first) > 1.);
    assert!(!w.actors_clear(first, 1));
    assert_eq!(w.spawn_position(1), Some(safe));
    let saved = offline(&w, Some(safe));
    w.unregister_player(1);
    assert_eq!(w.saved_players[&A], saved);
    let mut loaded = save_reopen(&w, &dir.path().join("fallback.bin"));
    let _rx = login(&mut loaded, 5, A);
    assert_eq!(profile(&loaded, 5), saved);
}

// Only one dry spawn column remains under open sky. This survives the
// loader rebuilding spawn_sites from terrain without test-side overrides.
#[test]
fn v29_disconnect_trapped_driver_retries_after_reopen_and_recovers_every_slot() {
    let dir = scratch();
    let path = dir.path().join("trapped.bin");
    let mut w = world();
    let _rx = login(&mut w, 1, A);
    let id = loaded_car(&mut w);
    board(&mut w, id, 1);
    assert!(advance(&mut w, 1).state.speed_mm_s() > 0);
    let p = w.players.get_mut(&1).unwrap();
    for slot in &mut p.character.inventory.slots {
        slot.get_or_insert_with(|| InventoryEntry {
            item_id: "exa:plank".into(),
            instance: None,
            quantity: 1,
        });
    }
    p.character.inventory.selected = 8;
    p.character.hp = 78;
    let life = p.character.life;
    let seat = p.character.body.position;
    let home = [28.5, 7., 32.5];
    for x in 0..64 {
        for z in 0..64 {
            if [x, z] != [28, 32] {
                w.terrain.set([x, 80, z], WOOD);
            }
        }
    }
    w.spawn_sites = terrain::spawn_sites(&w.terrain);
    assert_eq!(w.spawn_sites, [home]);
    block_exits(&mut w, 1);
    w.spawn_test_npc(90, home);
    assert!(w.spawn_position(1).is_none());
    assert!(w.snapshot_for(&path).is_err());
    let mut expected = w.frontier_snapshot().unwrap();
    expected.fleet.vehicles[0].revision += 1;
    let mut saved = offline(&w, None);
    assert_eq!(saved.inventory.len(), INVENTORY_SLOTS);
    w.unregister_player(1);
    assert_eq!(w.saved_players[&A], saved);
    assert_eq!(saved.pos, seat.map(f64::from));
    assert!(!saved.on_ground);
    assert_eq!(w.frontier_snapshot().unwrap(), expected);
    assert!(w.frontier.fleet.driven_by(1).is_none());
    assert_eq!(w.frontier.fleet.get(id).unwrap().state.speed_mm_s(), 0);
    assert!(w.snapshot_for(&path).unwrap().walking.is_empty());
    let mut loaded = save_reopen(&w, &path);
    for world in [&mut w, &mut loaded] {
        assert_eq!(world.spawn_sites, [home]);
        assert!(world.frontier_occupied(seat));
        assert_eq!(world.saved_players[&A], saved);
        for next in [2, 3] {
            let (tx, _rx) = mpsc::channel(8);
            let error = world
                .register_profile(next, A, "retry".into(), tx)
                .unwrap_err();
            assert_eq!(error.to_string(), "no unoccupied spawn position");
            assert_eq!(world.player_count(), 0);
            assert_eq!(world.saved_players[&A], saved);
            assert_eq!(world.survival.lives[&A], life);
            assert_eq!(world.frontier_snapshot().unwrap(), expected);
        }
    }
    let blocker = loaded.npcs.nearby(home, 1.).next().unwrap().0;
    loaded.npcs.despawn(blocker);
    let _rx = login(&mut loaded, 4, A);
    saved.pos = home.map(f64::from);
    saved.on_ground = true;
    assert_eq!(profile(&loaded, 4), saved);
    assert_eq!(loaded.players[&4].character.life, life);
    assert_eq!(loaded.frontier_snapshot().unwrap(), expected);
    loaded.unregister_player(4);
    let mut again = save_reopen(&loaded, &path);
    let _rx = login(&mut again, 5, A);
    assert_eq!(profile(&again, 5), saved);
    assert_eq!(again.frontier_snapshot().unwrap(), expected);
}
