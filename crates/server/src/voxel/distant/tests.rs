use super::*;

fn assembly(state: &State, key: Key) -> &Assembly {
    &state.tiles.peek(key).unwrap().assembly
}

fn queued(world: &VoxelWorld) -> &View {
    world.players[&1].view.distant.queued.as_ref().unwrap()
}

fn queued_mut(world: &mut VoxelWorld, id: u32) -> &mut View {
    world
        .players
        .get_mut(&id)
        .unwrap()
        .view
        .distant
        .queued
        .as_mut()
        .unwrap()
}

struct Observer {
    live: mpsc::Receiver<ServerMessage>,
    far: mpsc::Receiver<ServerMessage>,
}

fn register_observer(world: &mut VoxelWorld, id: u32, capacity: usize) -> Observer {
    let (tx, live) = mpsc::channel(capacity);
    world.register_player(id, tx).unwrap();
    let (far_tx, far) = mpsc::channel(FAR_QUEUE_CAPACITY);
    world.attach_distant_sender(id, far_tx).unwrap();
    Observer { live, far }
}

fn observer(world: &mut VoxelWorld, id: u32, center: [i32; 2]) -> Observer {
    let mut rx = register_observer(world, id, 64);
    world.players.get_mut(&id).unwrap().character.body.position = [
        center[0] as f32 * 16.0 + 0.5,
        110.0,
        center[1] as f32 * 16.0 + 0.5,
    ];
    world.stream_distant();
    while rx.far.try_recv().is_ok() {}
    rx
}

fn column_keys(column: [i32; 2]) -> [Key; 6] {
    [1, 2, 4, 8, 16, 32].map(|stride| key_for(column, stride))
}

fn single(world: &mut VoxelWorld, c: [i32; 2]) -> Vec<Input> {
    let key = key_for(c, 1);
    queued_mut(world, 1).nodes = vec![key];
    world.distant.wanted = column_keys(c).into();
    world.distant_input()
}

fn initial_input(world: &VoxelWorld, column: [i32; 2], blocks: Option<Vec<u8>>) -> Input {
    Input {
        queued: None,
        column,
        minimum: 1,
        revision: 0,
        seed: 17,
        towns: world.towns.clone(),
        blocks,
    }
}

fn cache_air(state: &mut State, column: [i32; 2], known: bool, minimum: u8) {
    state.cache_source(Output {
        sample: None,
        column,
        revision: 0,
        known,
        summary: Summary::from_column(vec![AIR; 32768], minimum),
    });
}

#[test]
fn terrain_credit_reserves_whole_near_columns_before_far_tiles() {
    let mut world = VoxelWorld::fixture(17);
    let mut rx = observer(&mut world, 1, [0, 0]);
    let c = [-4, 0];
    let inputs = single(&mut world, c);
    world.apply_distant(build_batch(inputs, &AtomicBool::new(false)));
    let budget = world.pace_terrain(1);
    world.stream_chunks();
    assert_eq!(rx.live.len(), SECTIONS_PER_COLUMN);
    assert_eq!(budget.available(), 0);
    budget.grant(terrain_budget::COLUMN - 1);
    world.stream_chunks();
    world.stream_distant();
    assert!(rx.far.try_recv().is_err());
    assert!(queued(&world).sent.is_empty());
    assert_eq!(world.distant.tiles.least_recent(), Some(key_for(c, 1)));
    assert_eq!(world.players[&1].view.sent_columns.len(), 1);
    assert_eq!(budget.available(), terrain_budget::COLUMN - 1);
    budget.grant(1);
    world.stream_chunks();
    assert_eq!(world.players[&1].view.sent_columns.len(), 2);
    assert_eq!(rx.live.len(), 2 * SECTIONS_PER_COLUMN);
    assert_eq!(budget.available(), 0);
    budget.grant(terrain_budget::COLUMN);
    world.stream_distant();
    let ServerMessage::DistantTile { key, blocks, .. } = rx.far.try_recv().unwrap() else {
        panic!("Missing deferred tile")
    };
    assert_eq!(key, key_for(c, 1));
    assert_eq!(world.distant.tiles.least_recent(), Some(key_for(c, 2)));
    assert_eq!(budget.available(), terrain_budget::COLUMN - blocks.len());
    world.stream_distant();
    assert!(rx.far.try_recv().is_err());
}

fn save_path() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = crate::test_dir("distant-tests");
    let path = dir.path().join("world3d.bin");
    (dir, path)
}

#[test]
fn keep_preview_does_not_commit_a_guard() {
    preview_chest(
        [-385, 34, 198],
        FurnitureKind::Toolbox.block(FurnitureFacing::PosX),
    );
}

#[test]
fn town_preview_renders_warehouse_without_committing_any_inventory() {
    preview_chest(
        [-256, 29, -77],
        FurnitureKind::Toolbox.block(FurnitureFacing::NegZ),
    );
}

#[test]
fn village_preview_renders_chest_without_committing_any_inventory() {
    for pos in [[945, 36, -1461], [926, 36, -1457], [926, 36, -1435]] {
        preview_chest(pos, CHEST);
    }
    preview_chest(
        [923, 36, -1435],
        FurnitureKind::MedicalCabinet.block(FurnitureFacing::PosX),
    );
    preview_chest(
        [923, 36, -1457],
        FurnitureKind::Shelf.block(FurnitureFacing::PosX),
    );
}

fn preview_chest([x, y, z]: [i32; 3], expected: u8) {
    let mut w = VoxelWorld::new(12345).unwrap();
    let c = [x.div_euclid(16), z.div_euclid(16)];
    let _rx = observer(&mut w, 1, [c[0] + 4, c[1]]);
    let before = w.containers.clone();
    let (_dir, path) = save_path();
    w.set_save_path(path.clone());
    let outputs = build_batch(single(&mut w, c), &AtomicBool::new(false));
    assert_eq!(
        outputs[0].summary.get(1).unwrap()
            [(x.rem_euclid(16) + 16 * (z.rem_euclid(16) + 16 * y)) as usize],
        expected
    );
    w.apply_distant(outputs);
    assert_eq!(w.containers, before);
    assert_eq!(w.npcs.len(), 3);
    assert!(!w.terrain.has_column(c) && !path.exists());
    w.save(&path).unwrap();
    let mut w = VoxelWorld::load(&path).unwrap();
    assert_eq!(w.containers, before);
    assert_eq!(w.npcs.len(), 3);
    assert!(!w.terrain.has_column(c));
    w.ensure_column(c).unwrap();
    assert!(!w.containers[&[x, y, z]].items.is_empty());
    if c == [-25, 12] {
        assert_eq!(w.npcs.len(), 4);
    }
}

#[test]
fn unknown_exact_preview_does_not_explore_or_save_and_child_can_arrive_first() {
    let mut world = VoxelWorld::fixture(17);
    let mut rx = observer(&mut world, 1, [-20, 10]);
    let c = [-24, 10];
    let before = world.terrain.clone();
    let inputs = single(&mut world, c);
    assert_eq!(inputs.len(), 1);
    assert!(inputs[0].blocks.is_none());
    let outputs = build_batch(inputs, &AtomicBool::new(false));
    assert_eq!(
        outputs[0].summary.get(1).unwrap(),
        terrain::build_column(17, c).unwrap()
    );
    world.apply_distant(outputs);
    world.stream_distant();
    assert!(matches!(
        rx.far.try_recv().unwrap(),
        ServerMessage::DistantTile { key, .. } if key == key_for(c, 1)
    ));
    assert!(assembly(&world.distant, key_for(c, 32)).blocks().is_none());
    assert_eq!(world.terrain, before);
    assert!(world.dirty_chunks.is_empty());
    let (_dir, path) = save_path();
    world.save(&path).unwrap();
    let restored = VoxelWorld::load(&path).unwrap();
    assert_eq!(restored.terrain, before);
    assert!(!restored.terrain.has_column(c));
}

#[test]
fn saved_facts_win_and_edits_invalidate_every_ancestor_without_rebuilding_others() {
    let mut world = VoxelWorld::fixture(17);
    let c = [-2, -1];
    let position = [-17, 127, -1];
    terrain::ensure_column(&mut world.terrain, 17, c).unwrap();
    world.terrain.set(position, PLANK);
    let (_dir, path) = save_path();
    world.save(&path).unwrap();
    let mut world = VoxelWorld::load(&path).unwrap();
    let _rx = observer(&mut world, 1, [2, -1]);
    let inputs = single(&mut world, c);
    let outputs = build_batch(inputs, &AtomicBool::new(false));
    assert_eq!(outputs[0].summary.get(1).unwrap()[32767], PLANK);
    world.apply_distant(outputs);
    for stride in [1, 2, 4, 8, 16, 32] {
        assert!(assembly(&world.distant, key_for(c, stride)).has(c));
    }
    queued_mut(&mut world, 1).sent.clear();
    let stale = initial_input(&world, c, Some(vec![AIR; 32768]));
    world.terrain.set(position, STONE);
    world.distant.invalidate(c);
    world.apply_distant(build_batch(vec![stale], &AtomicBool::new(false)));
    for stride in [1, 2, 4, 8, 16, 32] {
        assert!(!assembly(&world.distant, key_for(c, stride)).has(c));
    }
    let inputs = single(&mut world, c);
    world.apply_distant(build_batch(inputs, &AtomicBool::new(false)));
    assert_eq!(
        assembly(&world.distant, key_for(c, 1)).blocks().unwrap()[32767],
        STONE
    );
}

#[test]
fn teleport_generation_invalidates_sent_preview_and_ancestors_only_once() {
    let mut world = VoxelWorld::fixture(17);
    let mut rx = observer(&mut world, 1, [-20, 10]);
    let column = [-24, 10];
    let child = key_for(column, 1);
    let parent = key_for(column, 2);
    let columns = [[-24, 10], [-23, 10], [-24, 11], [-23, 11]];
    queued_mut(&mut world, 1).nodes = vec![child, parent];
    world.distant.wanted = columns.into_iter().flat_map(column_keys).collect();
    let outputs = build_batch(
        columns
            .into_iter()
            .map(|c| initial_input(&world, c, None))
            .collect(),
        &AtomicBool::new(false),
    );
    let ray = outputs[0].summary.get(1).unwrap();
    let y = (1..125)
        .rev()
        .find(|&y| (y..y + 3).all(|h| ray[256 * h] == AIR))
        .unwrap();
    world.apply_distant(outputs);
    world.stream_distant();
    let mut sent = BTreeSet::new();
    while let Ok(message) = rx.far.try_recv() {
        if let ServerMessage::DistantTile { key, revision, .. } = message {
            assert_eq!(revision, 0);
            sent.insert(key);
        }
    }
    assert!(sent.contains(&child) && sent.contains(&parent));
    let command = format!("/tp -383.5 {y} 160.5");
    world.chat(1, command.clone()).unwrap();
    world.finish_travel();
    assert_eq!(column_at(world.players[&1].character.body.position), column);
    assert!(world.terrain.has_column(column));
    let revision = world.distant.source_revision(column);
    assert!(revision > 0);
    for stride in [1, 2, 4, 8, 16, 32] {
        let key = key_for(column, stride);
        assert!(world.distant.tile_revision(key) > 0);
        assert!(!assembly(&world.distant, key).has(column));
    }
    world.tick += 30;
    let revisions = world.distant.tile_revisions.clone();
    world.chat(1, command).unwrap();
    assert_eq!(world.distant.source_revision(column), revision);
    assert_eq!(world.distant.tile_revisions, revisions);
}

#[test]
fn source_cache_is_reused_across_levels_and_empty_is_a_complete_result() {
    let mut world = VoxelWorld::fixture(17);
    let c = [0, 0];
    let _rx = observer(&mut world, 1, [0, 0]);
    world.distant.wanted = column_keys(c).into();
    cache_air(&mut world.distant, c, true, 1);
    assert!(assembly(&world.distant, key_for(c, 1))
        .blocks()
        .unwrap()
        .iter()
        .all(|&b| b == AIR));
    let other = [1, 0];
    let known = world.terrain.has_column(other);
    cache_air(&mut world.distant, other, known, 16);
    // Evict one derived tile; the full source is not generated/read again.
    let key = key_for(c, 1);
    world.distant.tiles.remove(key);
    queued_mut(&mut world, 1).nodes = vec![key];
    let mut patches = 0;
    assert!(world
        .distant_batch(BTreeSet::new(), &mut patches)
        .is_empty());
    assert!(assembly(&world.distant, key).blocks().is_none());
    assert_eq!(world.distant.sources.least_recent(), Some(c));
    patches = 1;
    assert!(world
        .distant_batch(BTreeSet::new(), &mut patches)
        .is_empty());
    assert_eq!(patches, 0);
    assert_eq!(world.distant.sources.least_recent(), Some(other));
    assert!(assembly(&world.distant, key).blocks().is_some());
}

#[test]
fn invalidating_a_complete_root_releases_only_the_source_and_coarse_layer() {
    let mut state = State::default();
    let column = [31, 31];
    let root = key_for(column, 32);
    state.wanted.insert(root);
    let summary = Summary::from_column(vec![AIR; 32768], 16);
    for z in 0..32 {
        for x in 0..32 {
            if [x, z] != column {
                state.feed([x, z], &summary);
            }
        }
    }
    let partial = assembly(&state, root).bytes();
    for revision in [0, 2] {
        assert_eq!(state.sources.occupancy(), [0, 0]);
        assert_eq!(state.tiles.occupancy(), [1, partial]);
        assert!(assembly(&state, root).blocks().is_none());
        state.cache_source(Output {
            sample: None,
            column,
            revision,
            known: false,
            summary: summary.clone(),
        });
        let coarse = assembly(&state, root).blocks().unwrap().len();
        assert_eq!(state.sources.occupancy(), [1, summary.bytes()]);
        assert_eq!(state.tiles.occupancy(), [1, partial + coarse]);
        assert_eq!(state.tiles.peek(root).unwrap().revision, revision);
        for _ in 0..2 {
            state.invalidate(column);
            assert_eq!(state.sources.occupancy(), [0, 0]);
            assert_eq!(state.tiles.occupancy(), [1, partial]);
        }
    }
}

#[test]
fn source_tokens_reject_exploration_change_but_allow_current_old_view_result() {
    let mut world = VoxelWorld::fixture(17);
    let c = [-24, 10];
    let _rx = observer(&mut world, 1, [-20, 10]);
    let inputs = single(&mut world, c);
    let outputs = build_batch(inputs, &AtomicBool::new(false));
    terrain::ensure_column(&mut world.terrain, 17, c).unwrap();
    world.apply_distant(outputs);
    assert_eq!(world.distant.sources.occupancy(), [0, 0]);
    let inputs = single(&mut world, c);
    let outputs = build_batch(inputs, &AtomicBool::new(false));
    world.players.get_mut(&1).unwrap().character.body.position[0] += 16.0;
    world.stream_distant();
    world.apply_distant(outputs);
    assert!(world.distant.sources.peek(c).is_some());
    let stale = initial_input(&world, c, Some(vec![AIR; 32768]));
    world.players.get_mut(&1).unwrap().character.body.position = [20000.0, 110.0, 20000.0];
    world.stream_distant();
    world.distant.sources.remove(c);
    world.apply_distant(build_batch(vec![stale], &AtomicBool::new(false)));
    assert_eq!(world.distant.sources.occupancy(), [0, 0]);
}

#[test]
fn near_stream_has_priority_and_worker_selection_is_fair_bounded_cancellable() {
    let mut world = VoxelWorld::fixture(17);
    let mut rx = register_observer(&mut world, 1, delivery::PREVIEW_RESERVE);
    world.stream_chunks();
    world.stream_distant();
    assert!(world.players[&1].view.distant.queued.is_none());
    assert!(world.distant_input().is_empty());
    assert!(matches!(
        rx.far.try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    ));
    let mut count = 0;
    while let Ok(m) = rx.live.try_recv() {
        assert!(matches!(m, ServerMessage::Chunk3d { .. }));
        count += 1;
    }
    assert_eq!(count, 8);
    let mut world = VoxelWorld::fixture(17);
    let _receivers: Vec<_> = (1..=3)
        .map(|id| observer(&mut world, id, [id as i32 * 400, 20]))
        .collect();
    for _ in 0..3 {
        let inputs = world.distant_input();
        assert_eq!(inputs.len(), 4);
        for id in 1..=3 {
            assert!(inputs.iter().any(|i| i.column[0].abs_diff(id * 400) <= 4));
        }
        assert!(build_batch(inputs, &AtomicBool::new(true)).is_empty());
    }
}

#[test]
fn closed_preview_queue_stops_work_without_advancing_view_or_stalling_live() {
    let mut world = VoxelWorld::fixture(17);
    let mut rx = observer(&mut world, 1, [0, 0]);
    rx.far.close();
    assert!(world.distant_input().is_empty());
    world.players.get_mut(&1).unwrap().character.body.position[0] += 16.;
    world.stream_distant();
    let view = queued(&world);
    assert_eq!((view.center, view.epoch), ([0, 0], 1));
    assert!(view.sent.is_empty());
    world.tick();
    assert!(std::iter::from_fn(|| rx.live.try_recv().ok())
        .any(|message| matches!(message, ServerMessage::World3d(_))));
}

fn world_with_cached_row() -> (VoxelWorld, Observer) {
    let mut world = VoxelWorld::fixture(17);
    let rx = observer(&mut world, 1, [0, 0]);
    for x in 0..4 {
        let column = [x, 0];
        let known = world.terrain.has_column(column);
        cache_air(&mut world.distant, column, known, 1);
    }
    (world, rx)
}

#[test]
fn far_backlog_cannot_consume_live_slots_and_stops_preview_work() {
    let (mut world, mut rx) = world_with_cached_row();
    world.stream_distant();
    let connection = &world.players[&1].connection;
    assert_eq!(connection.tx.capacity(), 64);
    assert_eq!(connection.distant_tx.as_ref().unwrap().capacity(), 0);
    assert!(world.distant_input().is_empty());
    assert!(matches!(
        rx.live.try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    ));

    let (mut snapshots, mut chunks) = (0, 0);
    for _ in 0..8 {
        world.tick();
        world.stream_distant();
        while let Ok(message) = rx.live.try_recv() {
            match message {
                ServerMessage::World3d(_) => snapshots += 1,
                ServerMessage::Chunk3d { .. } => chunks += 1,
                ServerMessage::DistantView { .. } | ServerMessage::DistantTile { .. } => {
                    panic!("display traffic entered the live queue")
                }
                _ => {}
            }
        }
        assert!(world.players.contains_key(&1));
        assert_eq!(rx.far.len(), FAR_QUEUE_CAPACITY);
        assert!(world.distant_input().is_empty());
    }
    assert!(snapshots > 0 && chunks > 0);
    let mut bytes = 0;
    while let Ok(message) = rx.far.try_recv() {
        let ServerMessage::DistantTile { blocks, .. } = message else {
            panic!("unexpected view change")
        };
        bytes += blocks.len();
    }
    assert!(bytes <= SEND_BYTES);
    world.unregister_player(1);
    assert!(matches!(
        rx.far.try_recv(),
        Err(mpsc::error::TryRecvError::Disconnected)
    ));
}

#[test]
fn sending_and_cache_payloads_have_hard_budgets() {
    let (mut world, mut rx) = world_with_cached_row();
    world.stream_distant();
    let (mut bytes, mut count) = (0, 0);
    while let Ok(m) = rx.far.try_recv() {
        if let ServerMessage::DistantTile { blocks, .. } = m {
            bytes += blocks.len();
            count += 1;
        }
    }
    assert!(bytes <= SEND_BYTES && count <= BATCH_COLUMNS);
    assert!(count > 0);
    let summary = Summary::from_column(vec![AIR; 32768], 1);
    let mut state = State::default();
    for i in 0..1200 {
        state.cache_source(Output {
            sample: None,
            column: [i, 0],
            revision: 0,
            known: false,
            summary: summary.clone(),
        });
        state.sources.occupancy();
    }
    assert!(state.sources.peek([0, 0]).is_none());
    assert_eq!(
        state.sources.occupancy()[1],
        state
            .sources
            .values()
            .map(|s| s.summary.bytes())
            .sum::<usize>()
    );
    for i in 0..TILE_ENTRIES + 1 {
        state.ensure_tile(Key {
            origin: [(i as i32 % 1024 - 512) * 32, (i as i32 / 1024) * 32],
            stride: 2,
        });
        state.tiles.occupancy();
    }
    assert_eq!(
        state.tiles.occupancy()[1],
        state
            .tiles
            .values()
            .map(|t| t.assembly.bytes())
            .sum::<usize>()
    );
}

#[test]
fn partial_enqueue_commits_only_the_queued_center_and_tile() {
    let mut world = VoxelWorld::fixture(17);
    let mut rx = observer(&mut world, 1, [0, 0]);
    let budget = world.pace_terrain(1);
    budget.grant(terrain_budget::COLUMN);
    let first = key_for([1, 0], 1);
    let second = key_for([2, 0], 1);
    for column in [[1, 0], [2, 0]] {
        cache_air(&mut world.distant, column, true, 1);
    }

    // The new view occupies one of the two slots, leaving room for just one tile.
    world.players.get_mut(&1).unwrap().character.body.position[0] = 16.5;
    world.stream_distant();
    let sent = BTreeMap::from([(first, 0)]);
    let wanted = world.distant.wanted.clone();
    assert_eq!(rx.far.len(), FAR_QUEUE_CAPACITY);
    assert_eq!(queued(&world).sent, sent);
    assert_eq!(budget.available(), terrain_budget::COLUMN);
    for x in [400, -400] {
        world.players.get_mut(&1).unwrap().character.body.position[0] = x as f32 * 16.0;
        world.stream_distant();
        let view = queued(&world);
        assert_eq!((view.epoch, view.center), (2, [1, 0]));
        assert_eq!(view.sent, sent);
        assert_eq!(world.distant.wanted, wanted);
        assert_eq!(budget.available(), terrain_budget::COLUMN);
    }
    assert!(matches!(
        rx.far.try_recv(),
        Ok(ServerMessage::DistantView {
            epoch: 2,
            center: [1, 0]
        })
    ));
    // With a free slot, work on the old center must still wait for the new view.
    assert!(world.distant_input().is_empty());
    world.players.get_mut(&1).unwrap().character.body.position[0] = 32.5;
    world.stream_distant();
    assert_eq!(queued(&world).sent, sent);
    assert_eq!(budget.available(), terrain_budget::COLUMN);
    assert!(
        matches!(rx.far.try_recv(), Ok(ServerMessage::DistantTile { epoch: 2, key, .. }) if key == first)
    );
    assert!(matches!(
        rx.far.try_recv(),
        Ok(ServerMessage::DistantView {
            epoch: 3,
            center: [2, 0]
        })
    ));
    world.stream_distant();
    assert!(
        matches!(rx.far.try_recv(), Ok(ServerMessage::DistantTile { epoch: 3, key, .. }) if key == second)
    );
    assert!(rx.far.try_recv().is_err());
    assert_eq!(budget.available(), 0);
    assert_eq!(
        queued(&world).sent,
        BTreeMap::from([(first, 0), (second, 0)])
    );
    world.unregister_player(1);
    world.stream_distant();
    assert!(world.distant.wanted.is_empty());
}

#[test]
fn shared_columns_are_sampled_once_in_rotating_player_order() {
    let mut world = VoxelWorld::fixture(17);
    let _second = observer(&mut world, 2, [0, 0]);
    let _first = observer(&mut world, 1, [0, 0]);
    let reserved = [-1, 0];
    let shared = [0, 0];
    for (id, columns) in [
        (1, [reserved, shared, [1, 0], [2, 0]]),
        (2, [reserved, shared, [-2, 0], [-3, 0]]),
    ] {
        queued_mut(&mut world, id).nodes = columns.map(|c| key_for(c, 1)).to_vec();
    }
    world.take_costs();
    let mut patches = CACHE_PATCHES;
    for (expected, copies) in [
        ([shared, [-2, 0], [1, 0], [-3, 0]], 2),
        ([shared, [1, 0], [-2, 0], [2, 0]], 3),
    ] {
        let inputs = world.distant_batch(BTreeSet::from([reserved]), &mut patches);
        assert_eq!(
            inputs.iter().map(|i| i.column).collect::<Vec<_>>(),
            expected
        );
        for input in inputs {
            assert_eq!(input.blocks.is_some(), input.column[0] >= 0);
            assert_eq!(input.minimum, 1);
        }
        assert_eq!(world.take_costs().copies, copies);
        assert_eq!(patches, CACHE_PATCHES);
    }
}

#[test]
fn cached_patches_share_one_allowance_across_players_and_refills() {
    let mut world = VoxelWorld::fixture(17);
    let _first = observer(&mut world, 1, [0, 0]);
    let _second = observer(&mut world, 2, [0, 0]);
    for (id, column) in [(1, [0, 0]), (2, [1, 0])] {
        let key = key_for(column, 1);
        queued_mut(&mut world, id).nodes = vec![key];
        cache_air(&mut world.distant, column, true, 1);
        world.distant.tiles.remove(key);
    }
    let first = key_for([0, 0], 1);
    let second = key_for([1, 0], 1);
    let mut patches = 1;
    for _ in 0..2 {
        assert!(world
            .distant_batch(BTreeSet::new(), &mut patches)
            .is_empty());
        assert_eq!(patches, 0);
        assert!(assembly(&world.distant, first).blocks().is_some());
        assert!(assembly(&world.distant, second).blocks().is_none());
        assert_eq!(world.distant.sources.least_recent(), Some([1, 0]));
    }
    patches = 1;
    assert!(world
        .distant_batch(BTreeSet::new(), &mut patches)
        .is_empty());
    assert_eq!(patches, 0);
    assert!(assembly(&world.distant, second).blocks().is_some());
    assert_eq!(world.distant.sources.least_recent(), Some([0, 0]));
}
