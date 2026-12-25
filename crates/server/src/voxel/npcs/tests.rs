use super::*;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

mod vision;
mod walking;

fn tank(origin: [i32; 3]) -> Equipment {
    Equipment {
        id: 1,
        revision: 0,
        kind: EquipmentKind::Tank,
        origin,
        axis: 0,
        pipe_ends: None,
        tank_size: None,
        column_design: None,
        contents: vec![],
        internal_energy_j: 0.,
        enabled: false,
        unit_enabled: false,
        utility: None,
        opening: 1.,
        pump_reversed: false,
        thermal: None,
        reading: None,
    }
}

impl VoxelWorld {
    pub(in crate::voxel) fn spawn_test_npc(&mut self, i: u32, position: [f32; 3]) -> Entity {
        self.npcs.spawn((Npc {
            uuid: (u128::from(i) + 1).to_le_bytes(),
            actor: Actor3d {
                id: (1 << 31) + i,
                kind: 1,
                position,
                yaw: 0.,
                hp: 30,
                max_hp: 30,
            },
            body: Body {
                position,
                ..Default::default()
            },
            attack_tick: 0,
        },))
    }
}

pub(super) fn player(
    w: &mut VoxelWorld,
    id: u32,
    position: [f32; 3],
) -> mpsc::Receiver<ServerMessage> {
    // Deliberately too small for a column. Isolate simulation and live snapshots.
    let (tx, rx) = mpsc::channel(4);
    w.register_at(id, tx, position).unwrap();
    w.players.get_mut(&id).unwrap().actions.flying = true;
    rx
}

pub(super) fn snapshot(rx: &mut mpsc::Receiver<ServerMessage>) -> Snapshot3d {
    envelope(rx).snapshot
}

pub(super) fn survival_peer(w: &mut VoxelWorld) -> mpsc::Receiver<ServerMessage> {
    let body = w.players[&1].character.body;
    w.unregister_player(1);
    w.mode = GameMode::Survival;
    let (tx, rx) = mpsc::channel(4);
    w.register_profile(1, [1; 16], "Listener".into(), tx)
        .unwrap();
    let p = w.players.get_mut(&1).unwrap();
    p.character.body = body;
    p.actions.flying = true;
    p.character.inventory.slots.fill(None);
    rx
}

fn envelope(
    rx: &mut mpsc::Receiver<ServerMessage>,
) -> Box<exa_protocol::frontier::world::WorldFrame> {
    while let Ok(msg) = rx.try_recv() {
        if let ServerMessage::World3d(s) = msg {
            assert!(s.snapshot.actors.windows(2).all(|p| p[0].id < p[1].id));
            return s;
        }
    }
    panic!("missing live snapshot")
}

fn consistent(npcs: &Npcs) -> bool {
    let mut indexed = std::collections::HashSet::new();
    npcs.cells.iter().all(|(&key, bucket)| {
        !bucket.is_empty()
            && bucket.iter().all(|&h| {
                indexed.insert(h)
                    && npcs.world.get::<&Npc>(h).is_ok_and(|n| {
                        n.actor.position == n.body.position && cell(n.body.position) == key
                    })
            })
    }) && indexed.len() == npcs.len() as usize
}

#[test]
fn nearer_occluded_player_does_not_mask_visible_player_on_either_client() {
    let mut w = VoxelWorld::fixture(42);
    w.npcs.clear();
    let mut a = player(&mut w, 1, [35.5, 7., 34.5]);
    let mut b = player(&mut w, 2, [32.5, 7., 40.5]);
    w.terrain.set([34, 8, 34], STONE);
    let start = [32.5, 7., 34.5];
    w.spawn_test_npc(1, start);
    let mut previous = start;
    for _ in 0..10 {
        w.tick();
        let actors = snapshot(&mut a).actors;
        assert_eq!(actors, snapshot(&mut b).actors);
        let zombie = &actors[2];
        assert_eq!(zombie.kind, 1);
        assert!(zombie.position[2] > previous[2]);
        assert!((zombie.position[0] - start[0]).abs() < 0.001);
        previous = zombie.position;
    }
}

#[test]
fn crossing_negative_column_reopen_and_stale_index_detection() {
    let mut w = VoxelWorld::fixture(12345);
    assert!(consistent(&w.npcs));
    w.npcs.clear();
    for x in [-2, -1] {
        w.ensure_column([x, 1]).unwrap();
    }
    // Crossing the seam is a walking test. Supply a real floor on both sides.
    for x in -21..=-15 {
        w.terrain.set([x, 109, 25], STONE);
    }
    let h = w.spawn_test_npc(1, [-15.99, 110., 25.5]);
    let mut rx = player(&mut w, 1, [-20., 110., 25.5]);
    let columns = w.terrain.columns();
    w.tick();
    assert!(snapshot(&mut rx).actors[1].position[0] < -16.);
    assert_eq!(w.terrain.columns(), columns);
    assert!(consistent(&w.npcs));
    assert_eq!(
        w.npcs.nearby([-16.04, 110., 25.5], 0.05).next().unwrap().0,
        h
    );
    w.unregister_player(1);
    let before = w.captured_entities().unwrap();
    w.tick();
    assert_eq!(before, w.captured_entities().unwrap());
    let dir = crate::test_dir("npc-reopen-tests");
    let path = dir.path().join("world3d.bin");
    w.save(&path).unwrap();
    let mut reopened = VoxelWorld::load(&path).unwrap();
    assert_eq!(before, reopened.captured_entities().unwrap());
    assert!(consistent(&reopened.npcs));
    let mut rx = player(&mut reopened, 2, [-20., 110., 25.5]);
    reopened.tick();
    assert_eq!(snapshot(&mut rx).actors[1].id, before[0].network_id);
    assert!(consistent(&reopened.npcs));
    w.npcs.cells.entry([0, 0]).or_default().push(h);
    assert!(!consistent(&w.npcs));
    w.npcs.cells.remove(&[0, 0]);
    w.npcs.despawn(h);
    assert!(consistent(&w.npcs));
    w.npcs.cells.insert([-5, 6], vec![h]);
    assert!(!consistent(&w.npcs));
}

#[test]
fn distance_tiers_overlap_separation_death_and_wake_use_one_fixed_step() {
    let mut w = VoxelWorld::fixture(42);
    w.npcs.clear();
    let pos = [8., 24., 32.];
    let mut a = player(&mut w, 1, pos);
    let mut b = player(&mut w, 2, [9., 24., 32.]);
    let near = w.spawn_test_npc(1, [12., 24., 32.]);
    let outer = w.spawn_test_npc(2, [30., 24., 32.]);
    let far = w.spawn_test_npc(3, [60., 24., 32.]);
    let columns = w.terrain.columns();
    let mut changes = [0; 3];
    let heights = |w: &VoxelWorld| [near, outer, far].map(|h| w.npcs.npc(h).body.position[1]);
    let mut before = heights(&w);
    for _ in 0..PERIOD * 2 {
        w.tick();
        let after = heights(&w);
        for i in 0..3 {
            changes[i] += usize::from(after[i] < before[i]);
        }
        before = after;
        let sa = snapshot(&mut a);
        assert_eq!(sa.actors, snapshot(&mut b).actors);
        assert_eq!(sa.actors.len(), 4);
        assert!(consistent(&w.npcs));
    }
    assert_eq!(changes, [12, 2, 0]);
    assert!((w.npcs.npc(near).body.velocity[1] + 12. * 23. / 30.).abs() < 0.001);
    assert!((w.npcs.npc(outer).body.velocity[1] + 2. * 23. / 30.).abs() < 0.001);
    w.tick = 3000;
    w.restart_inline_after_skip();
    w.players.get_mut(&2).unwrap().character.body.position = [59., 24., 32.];
    w.tick();
    let sa = snapshot(&mut a);
    let sb = snapshot(&mut b);
    assert_eq!(sa.actors.len(), 4);
    assert_eq!(sb.actors.last().unwrap().id, (1 << 31) + 3);
    assert_eq!(sb.hp, 96);
    assert!((w.npcs.npc(far).body.velocity[1] + 23. / 30.).abs() < 0.001);
    w.players.get_mut(&2).unwrap().character.body.position = [9., 24., 32.];
    w.tick();
    assert_eq!(snapshot(&mut a).actors, snapshot(&mut b).actors);
    let sleeping = w.npcs.npc(far).body;
    w.unregister_player(1);
    w.players.get_mut(&2).unwrap().character.life.died_at = Some(w.clock);
    w.players.get_mut(&2).unwrap().character.hp = 0;
    let frozen = heights(&w);
    // A synthetic retired body in sandbox must stay off the wire.
    assert_eq!(w.rejected_step(2).hp, 0);
    assert_eq!(heights(&w), frozen);
    assert_eq!(w.npcs.npc(far).body, sleeping);
    assert_eq!(w.terrain.columns(), columns);
}

#[test]
fn collision_across_cell_edge_and_tied_targets_are_deterministic() {
    let mut w = VoxelWorld::fixture(42);
    w.npcs.clear();
    let mut b = player(&mut w, 2, [33., 7., 34.]);
    let mut a = player(&mut w, 1, [31., 7., 34.]);
    let h = w.spawn_test_npc(1, [32., 7., 34.]);
    w.tick = 29;
    w.tick();
    assert_eq!(snapshot(&mut a).hp, 96);
    assert_eq!(snapshot(&mut b).hp, 100);
    w.unregister_player(2);
    let behind = w.spawn_test_npc(2, [32.65, 7., 34.]);
    // Leave the target outside the 1.25 m stop range until the rear NPC
    // reaches its neighbour. Sprinting first would put both NPCs in reach.
    for _ in 0..4 {
        w.tick();
        snapshot(&mut a);
    }
    for seq in 1..=10 {
        w.input(
            1,
            seq,
            PlayerInput {
                strafe: 1.,
                sprint: true,
                ..Default::default()
            },
        )
        .unwrap();
        w.tick();
        let s = snapshot(&mut a);
        let front = w.npcs.npc(h).body.position[0];
        let rear = w.npcs.npc(behind).body.position[0];
        assert!(front - s.body.position[0] >= 2. * exa_simulation::RADIUS - 0.001);
        assert!(rear - front >= 2. * exa_simulation::RADIUS - 0.001);
        assert!(consistent(&w.npcs));
    }
    assert!(w.players[&1].character.body.position[0] > 31.3);
    assert!(w.npcs.npc(behind).body.position[0] < 32.65);
}

#[test]
fn maximum_archive_population_fits_live_frame_without_clipping() {
    let mut w = VoxelWorld::fixture(42);
    w.npcs.clear();
    let mut rx = player(&mut w, 1, [8., 24., 32.]);
    for i in (0..10_000).rev() {
        w.spawn_test_npc(
            i,
            [
                44. + (i % 10) as f32,
                7. + ((i / 10) % 25) as f32,
                (i / 250) as f32,
            ],
        );
    }
    w.tick();
    let s = envelope(&mut rx);
    assert_eq!(s.snapshot.actors.len(), 10_001);
    let size = rmp_serde::to_vec(&ServerMessage::World3d(s)).unwrap().len();
    eprintln!("10000 NPC snapshot bytes={size}");
    assert!(size < exa_codec::frame::MAX_BODY);
}

#[test]
fn snapshot_edges_follow_movement_and_melee_removes_from_both_indexes() {
    let mut w = VoxelWorld::fixture(42);
    w.npcs.clear();
    let mut rx = player(&mut w, 1, [8., 24., 32.]);
    let h = w.spawn_test_npc(1, [56., 24., 32.]);
    for (x, count) in [(8., 2), (7.99, 1), (8.1, 2)] {
        w.players.get_mut(&1).unwrap().character.body.position[0] = x;
        w.tick();
        assert_eq!(snapshot(&mut rx).actors.len(), count);
    }
    w.npcs.update(h, |n| {
        n.body.position = [8.1, 24., 30.];
        n.actor.hp = 10;
    });
    w.tick = 30;
    w.restart_inline_after_skip();
    w.input(
        1,
        1,
        PlayerInput {
            attack: true,
            ..Default::default()
        },
    )
    .unwrap();
    w.tick();
    let s = snapshot(&mut rx);
    assert_eq!(s.seq, 1);
    assert_eq!(s.actors.len(), 1);
    assert!(w.npcs.is_empty());
    assert!(consistent(&w.npcs));
}

#[test]
fn locality_profile() {
    let mut baseline = None;
    for (local, remote) in [(4, 0), (4, 9996), (100, 0)] {
        let mut w = VoxelWorld::fixture(42);
        w.npcs.clear();
        let mut rx = player(&mut w, 1, [32., 7., 34.]);
        for i in 0..local {
            w.spawn_test_npc(i, [27.5 + (i % 10) as f32, 7., 28.5 + (i / 10) as f32]);
        }
        // Synthetic distribution only. No terrain, saving or generation at these sites.
        for i in 0..remote {
            w.spawn_test_npc(
                i + local,
                [-200. - (i % 100) as f32 * 16., 7., (i / 100) as f32 * 16.],
            );
        }
        let mut times = Vec::new();
        let mut bytes = 0;
        let mut totals = steering::Stats::default();
        for _ in 0..120 {
            let start = Instant::now();
            w.tick();
            times.push(start.elapsed().as_micros());
            totals.record(&w.npcs.routes);
            let s = envelope(&mut rx);
            assert_eq!(s.snapshot.actors.len(), local as usize + 1);
            bytes = bytes.max(rmp_serde::to_vec(&ServerMessage::World3d(s)).unwrap().len());
        }
        times.sort_unstable();
        let visits = w.npcs.visits.load(Relaxed);
        eprintln!("local={local} remote={remote} ticks=120 visits={visits} max_bytes={bytes} {totals:?} us p50={} p95={} p99={} peak={}",times[59],times[113],times[118],times[119]);
        if local == 4 {
            assert_eq!(*baseline.get_or_insert((visits, bytes)), (visits, bytes));
        }
        assert!(consistent(&w.npcs));
    }
}
