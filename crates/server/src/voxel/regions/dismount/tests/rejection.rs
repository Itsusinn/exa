use super::*;

fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all.extend(files(&path));
        } else {
            all.insert(path.clone(), fs::read(path).unwrap());
        }
    }
    all
}

fn rejected(w: &VoxelWorld, path: &Path, reason: &str) {
    let sequence = w.checkpoints.next.load(Ordering::Relaxed);
    let error = w.snapshot_for(path).err().expect("invalid frame accepted");
    assert!(format!("{error:#}").contains(reason), "{error:#}");
    assert_eq!(w.checkpoints.next.load(Ordering::Relaxed), sequence);
}

#[test]
fn v29_missing_spawn_after_blocked_exits_preserves_all_references_then_recovers() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = seated();
    w.set_save_path(path.clone());
    let original = exit(&w, 1).unwrap();
    w.checkpoint().unwrap();
    let bytes = files(dir.path());
    block_exits(&mut w, 1);
    let before = w.frontier_snapshot().unwrap();
    let driver = profile(&w, 1);
    let revision = w.frontier.fleet.driven_by(1).unwrap().revision;
    let sites = std::mem::take(&mut w.spawn_sites);
    rejected(&w, &path, "no safe exit or spawn");
    assert!(w.checkpoint_snapshot().is_err());
    w.spawn_sites.push(PARK);
    assert!(w.checkpoint().is_err());
    assert_eq!(files(dir.path()), bytes);
    assert_eq!(w.frontier_snapshot().unwrap(), before);
    assert_eq!(profile(&w, 1), driver);
    assert_eq!(w.frontier.fleet.driven_by(1).unwrap().revision, revision);
    assert_eq!(
        VoxelWorld::load(&path).unwrap().saved_players[&A].pos,
        original.map(f64::from)
    );
    w.spawn_sites = sites;
    let safe = w.spawn_position(1).unwrap();
    assert_ne!(safe, original);
    w.checkpoint().unwrap();
    assert_ne!(fs::read(&path).unwrap(), bytes[&path]);
    let mut loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(loaded.frontier_snapshot().unwrap(), before);
    let _rx = login(&mut loaded, 11, A);
    assert_eq!(loaded.players[&11].character.body.position, safe);
}

#[test]
fn v29_refuses_unbound_duplicate_dead_or_misplaced_drivers_before_projection() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = seated();
    let seat = w.players[&1].character.body.position;
    let _rx = login(&mut w, 2, B);
    let second = car(&mut w, [33.5, 7., 36.5], 0.);
    board(&mut w, second, 2);
    let other = w.players[&2].character.body.position;
    w.players.get_mut(&1).unwrap().character.body.position = other;
    rejected(&w, &path, "invalid driver seat");
    w.players.get_mut(&1).unwrap().character.body.position = seat;
    w.players.get_mut(&2).unwrap().profile.uuid = Some(A);
    rejected(&w, &path, "duplicate driver");
    w.players.get_mut(&2).unwrap().profile.uuid = Some([91; 16]);
    rejected(&w, &path, "returning character");
    w.players.get_mut(&2).unwrap().profile.uuid = Some(B);
    w.players.get_mut(&2).unwrap().character.life.generation += 1;
    rejected(&w, &path, "returning character");
    w.players.get_mut(&2).unwrap().character.life.generation -= 1;
    w.players.get_mut(&2).unwrap().character.body.velocity[0] = f32::NAN;
    rejected(&w, &path, "Motion");
    w.players.get_mut(&2).unwrap().character.body.velocity[0] = 0.;
    w.players
        .get_mut(&2)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    rejected(&w, &path, "invalid or duplicate driver");
    // Force an orphan independently of future online cleanup behavior.
    w.players.remove(&2);
    rejected(&w, &path, "unregistered driver");
    // Retire before forcing a seat so future death cleanup cannot clear it.
    let mut dead = world();
    let _rx = login(&mut dead, 2, B);
    dead.players
        .get_mut(&2)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    dead.end_life(2);
    assert!(dead.awaiting_successor(2));
    let id = car(&mut dead, PARK, 0.);
    board(&mut dead, id, 2);
    rejected(&dead, &path, "invalid or duplicate driver");
    assert!(!path.exists());
}

#[test]
fn v29_survival_guest_and_sandbox_profile_cannot_own_checkpoint_seats() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = world();
    let (tx, _rx) = mpsc::channel(32);
    w.register_player(1, tx).unwrap();
    let id = car(&mut w, PARK, 0.);
    board(&mut w, id, 1);
    rejected(&w, &path, "anonymous driver");
    let mut sandbox = VoxelWorld::fixture(12345);
    sandbox.npcs.clear();
    let _rx = login(&mut sandbox, 1, A);
    let id = car(&mut sandbox, PARK, 0.);
    board(&mut sandbox, id, 1);
    rejected(&sandbox, &path, "occupied vehicle");
}

#[test]
fn v29_spawn_never_masks_invalid_support_seat_clearance_or_live_overlap() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = seated();
    assert!(w.spawn_position(1).is_some());
    w.terrain.set([40, 6, 30], AIR);
    rejected(&w, &path, "invalid occupied pose");
    w.terrain.set([40, 6, 30], GRASS);
    // Above the parked body, but within the occupied headroom.
    w.terrain.set([40, 9, 30], STONE);
    rejected(&w, &path, "invalid occupied pose");
    w.terrain.set([40, 9, 30], AIR);
    w.spawn_test_npc(5, PARK);
    rejected(&w, &path, "invalid occupied pose");
    assert!(!path.exists());
}

#[test]
fn v29_projection_keeps_guest_tool_audit_and_writer_ordering() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = world();
    let _rx = login(&mut w, 1, A);
    let (tx, _guest) = mpsc::channel(32);
    w.register_player(2, tx).unwrap();
    let id = car(&mut w, PARK, 0.);
    change(
        &mut w,
        id,
        Change::Deposit {
            slot: 8,
            item: knife(),
        },
    );
    board(&mut w, id, 1);
    let stale = w.snapshot_for(&path).unwrap();
    w.save(&path).unwrap();
    let bytes = files(dir.path());
    assert_eq!(stale.write().unwrap_err().to_string(), "stale checkpoint");
    w.players.get_mut(&2).unwrap().character.inventory.slots[4] = Some(knife());
    assert!(w
        .save(&path)
        .unwrap_err()
        .to_string()
        .contains("DuplicateTool"));
    assert_eq!(files(dir.path()), bytes);
}

// A spawn at the far edge of the fixture is outside the vehicle query
// and the zombie activation radius. Place a body above its dry surface.
fn vertical_sites(w: &mut VoxelWorld) -> [[f32; 3]; 3] {
    block_exits(w, 1);
    let first = terrain::standing_position(&w.terrain, 0, 30).unwrap();
    let next = terrain::standing_position(&w.terrain, 0, 34).unwrap();
    let above = [first[0], first[1] + 1.2, first[2]];
    assert!(distance(first, above) > 1.);
    assert!(survivors::actor_bounds(first).overlaps(&survivors::actor_bounds(above)));
    w.spawn_sites = vec![first, next];
    [first, next, above]
}

enum Airborne {
    Player,
    Zombie,
}

fn vertical_fallback(blocker: Airborne, has_alternative: bool) {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = seated();
    let original = exit(&w, 1).unwrap();
    w.save(&path).unwrap();
    let bytes = files(dir.path());
    let _player = matches!(blocker, Airborne::Player).then(|| login(&mut w, 2, B));
    let [first, next, above] = vertical_sites(&mut w);
    match &blocker {
        Airborne::Player => {
            let body = &mut w.players.get_mut(&2).unwrap().character.body;
            body.position = above;
            body.grounded = false;
            body.velocity[1] = 1.;
        }
        Airborne::Zombie => {
            assert!(w
                .players
                .values()
                .all(|p| distance(p.character.body.position, above) > 32.));
            w.spawn_test_npc(99, above);
        }
    }
    if !has_alternative {
        w.spawn_sites.truncate(1);
    }
    // Ordinary spawns and checkpoint fallback both reject this overlap.
    assert_eq!(w.spawn_position(1), has_alternative.then_some(next));
    assert!(!w.actors_clear(first, 1));
    let players = w.captured_players().unwrap();
    let entities = w.captured_entities().unwrap();
    let frontier = w.frontier_snapshot().unwrap();
    let state = w.frontier.fleet.driven_by(1).unwrap().state;
    let frame = if has_alternative {
        let frame = w.snapshot_for(&path).unwrap();
        assert_eq!(projected(&frame, A), next);
        Some(frame)
    } else {
        rejected(&w, &path, "no safe exit or spawn");
        assert!(w.save(&path).is_err());
        None
    };
    assert_eq!(w.captured_players().unwrap(), players);
    assert_eq!(w.captured_entities().unwrap(), entities);
    assert_eq!(w.frontier_snapshot().unwrap(), frontier);
    assert_eq!(w.frontier.fleet.driven_by(1).unwrap().state, state);
    assert_eq!(files(dir.path()), bytes);
    let expected = if let Some(frame) = frame {
        frame.write().unwrap();
        next
    } else {
        original
    };
    let mut loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(loaded.saved_players[&A].pos, expected.map(f64::from));
    let _other =
        (has_alternative && matches!(blocker, Airborne::Player)).then(|| login(&mut loaded, 8, B));
    let _rx = login(&mut loaded, 7, A);
    assert_eq!(loaded.players[&7].character.body.position, expected);
}

#[test]
fn v29_vertical_player_skips_intersecting_spawn() {
    vertical_fallback(Airborne::Player, true);
}

#[test]
fn v29_vertical_player_blocks_last_spawn() {
    vertical_fallback(Airborne::Player, false);
}

#[test]
fn v29_vertical_sleeping_zombie_skips_intersecting_spawn() {
    vertical_fallback(Airborne::Zombie, true);
}

#[test]
fn v29_vertical_sleeping_zombie_blocks_last_spawn() {
    vertical_fallback(Airborne::Zombie, false);
}

#[test]
fn v29_vertical_staged_driver_blocks_overlap_but_not_face_contact() {
    let mut w = seated();
    let [first, next, above] = vertical_sites(&mut w);
    let car = w.frontier.fleet.driven_by(1).unwrap();
    // A synthetic reservation isolates the staged slice from live actors.
    assert_eq!(w.checkpoint_exit(1, car, &[above]).unwrap(), next);
    let touching = [first[0], first[1] + exa_simulation::HEIGHT, first[2]];
    assert_eq!(w.checkpoint_exit(1, car, &[touching]).unwrap(), first);
}
