use super::emitter::BACKLOG;
use super::*;
use crate::voxel::npcs::tests::{player, snapshot};
use std::time::Instant;

const ORIGIN: [f32; 3] = [32.5, 7., 34.5];
const HIDDEN: [f32; 3] = [32.5, 7., 38.5];

fn arena() -> (VoxelWorld, Entity, mpsc::Receiver<ServerMessage>) {
    let mut w = VoxelWorld::fixture(42);
    w.npcs.clear();
    let h = w.spawn_test_npc(1, ORIGIN);
    let rx = player(&mut w, 1, HIDDEN);
    for x in 25..41 {
        for y in 7..=9 {
            w.terrain.set([x, y, 36], STONE);
        }
    }
    w.tick = 29;
    (w, h, rx)
}

fn echo(w: &VoxelWorld, h: Entity) -> Option<(u32, [f32; 3], u64, u8)> {
    match &*w.npcs.world.get::<&Hearing>(h).unwrap() {
        Hearing::Heard { point, strength } => {
            Some((point.player, point.point, point.tick, *strength))
        }
        Hearing::Silent | Hearing::DismissedThrough(_) => None,
    }
}

fn swing(w: &mut VoxelWorld, id: u32, seq: u32) {
    w.input(
        id,
        seq,
        PlayerInput {
            attack: true,
            ..Default::default()
        },
    )
    .unwrap();
}

#[test]
fn stride_accumulates_distance_only_on_ground_and_pushes_are_silent() {
    for mode in ["walking", "jump", "flying", "wall", "idle"] {
        let (mut w, h, mut rx) = arena();
        let p = w.players.get_mut(&1).unwrap();
        p.actions.flying = mode == "flying";
        if mode == "wall" {
            p.character.body.position[0] = 33.7;
            for y in 7..=9 {
                w.terrain.set([34, y, 38], STONE);
            }
        }
        for seq in 1..=16 {
            let walking = mode == "walking";
            w.input(
                1,
                seq,
                PlayerInput {
                    strafe: if mode == "idle" { 0. } else { 1. },
                    jump: mode == "jump" && seq == 1,
                    ..Default::default()
                },
            )
            .unwrap();
            w.tick();
            let s = snapshot(&mut rx);
            assert_eq!(
                w.npcs.noise_stats.sources,
                usize::from(walking && matches!(seq, 8 | 15)),
                "{mode} {seq} {:?}",
                s.body
            );
            // The 3-high wall cannot be crossed by the short wave.
            assert!(echo(&w, h).is_none());
        }
    }
}

#[test]
fn footfall_around_screen_is_heard_and_visible_player_takes_priority() {
    let (mut w, h, mut rx) = arena();
    w.npcs.update(h, |n| n.body.position = [33.5, 7., 35.5]);
    for y in [7, 9] {
        w.terrain.set([33, y, 36], AIR);
    }
    w.players.get_mut(&1).unwrap().actions.flying = false;
    for seq in 1..=8 {
        w.input(
            1,
            seq,
            PlayerInput {
                strafe: 1.,
                ..Default::default()
            },
        )
        .unwrap();
        w.tick();
        snapshot(&mut rx);
    }
    let (_, point, tick, remaining) = echo(&w, h).unwrap();
    assert_eq!(tick, w.tick);
    assert_eq!(point, w.players[&1].character.body.position);
    assert_eq!(remaining, 2);
    let mut second = player(&mut w, 2, [37.5, 7., 35.5]);
    let previous = w.npcs.npc(h).body.position;
    w.tick();
    assert!(echo(&w, h).is_none());
    assert_eq!(snapshot(&mut second).actors, snapshot(&mut rx).actors);
    assert!(w.npcs.npc(h).body.position[0] > previous[0]);
    w.players.get_mut(&2).unwrap().character.body.position = [37.5, 7., 38.5];
    swing(&mut w, 1, 9);
    w.tick();
    assert_eq!(w.npcs.noise_stats.heard, 1);
    assert!(echo(&w, h).is_none());
    assert!(w.npcs.npc(h).body.position[0] > previous[0] + 0.07);
}

#[test]
fn swing_hit_miss_cooldown_and_no_blind_attacks() {
    for hit in [false, true] {
        let (mut w, h, mut rx) = arena();
        w.npcs.update(h, |n| n.body.position = [32.5, 7., 35.68]);
        w.players.get_mut(&1).unwrap().character.body.position = [32.5, 7., 37.31];
        if hit {
            for y in 7..=9 {
                w.terrain.set([32, y, 36], AIR);
            }
        } else {
            // Keep the listener inside attack range even if it tries to detour.
            for [x, z] in [[31, 35], [33, 35], [32, 34]] {
                w.terrain.set([x, 7, z], STONE);
            }
        }
        for seq in 1..=13 {
            swing(&mut w, 1, seq);
            w.tick();
            let s = snapshot(&mut rx);
            assert_eq!(
                w.npcs.noise_stats.sources,
                usize::from(seq == 1 || seq == 13)
            );
            if !hit {
                assert!(distance(w.npcs.npc(h).body.position, s.body.position) < 1.65);
                assert!(echo(&w, h).is_some());
                assert_eq!(s.hp, 100);
                assert_eq!(w.npcs.npc(h).attack_tick, 0);
            }
        }
        assert_eq!(w.npcs.npc(h).actor.hp, if hit { 10 } else { 30 });
    }
}

#[test]
fn static_goal_survives_hidden_motion_and_stops_on_arrival() {
    let (mut w, h, mut rx) = arena();
    swing(&mut w, 1, 1);
    w.tick();
    snapshot(&mut rx);
    let (_, point, tick, _) = echo(&w, h).unwrap();
    assert_eq!((point, tick), (HIDDEN, 30));
    assert!(w.npcs.npc(h).body.position[2] > ORIGIN[2]);
    w.players.get_mut(&1).unwrap().character.body.position = [46., 7., 38.5];
    for y in 7..=9 {
        w.terrain.set([32, y, 36], AIR);
    }
    for _ in 0..105 {
        w.tick();
        snapshot(&mut rx);
        assert_eq!(w.npcs.noise_stats.sources, 0);
        let pos = w.npcs.npc(h).body.position;
        assert!((pos[0] - ORIGIN[0]).abs() < 0.01);
        if distance(pos, HIDDEN) > ARRIVAL {
            assert_eq!(echo(&w, h).unwrap().1, HIDDEN);
        }
    }
    assert!(distance(w.npcs.npc(h).body.position, HIDDEN) <= ARRIVAL);
    assert_eq!(echo(&w, h), None);
}

#[test]
fn simultaneous_sounds_prefer_remaining_strength_then_lower_id() {
    for (z, winner) in [(38.5, 1), (37.5, 2)] {
        let (mut w, h, mut rx) = arena();
        w.players.get_mut(&1).unwrap().character.body.position[0] = 31.5;
        let mut b = player(&mut w, 2, [33.5, 7., z]);
        w.npcs.last_emitter = 1;
        swing(&mut w, 2, 1);
        swing(&mut w, 1, 1);
        w.tick();
        assert_eq!(snapshot(&mut rx).actors, snapshot(&mut b).actors);
        assert_eq!(w.npcs.noise_stats.heard, 2);
        assert_eq!(echo(&w, h).unwrap().0, winner);
    }
}

#[test]
fn dismissal_blocks_delayed_sounds_until_a_newer_one_arrives() {
    let mut hearing = Hearing::default();
    let sound = |tick| Sighting {
        player: 1,
        point: HIDDEN,
        token: Default::default(),
        tick,
    };
    hearing.dismiss(9);
    hearing.record(sound(9), 20);
    assert!(matches!(hearing, Hearing::DismissedThrough(9)));
    hearing.record(sound(10), 1);
    hearing.record(sound(9), 20);
    assert!(matches!(hearing, Hearing::Heard { strength: 1, .. }));
}

#[test]
fn lifecycle_clears_stride_pending_and_investigation_without_empty_server_replay() {
    for mode in ["reconnect", "travel", "sandbox", "survival"] {
        let (mut w, h, mut rx) = arena();
        if mode == "survival" {
            rx = crate::voxel::npcs::tests::survival_peer(&mut w);
        }
        swing(&mut w, 1, 1);
        w.tick();
        snapshot(&mut rx);
        let before = w.npcs.npc(h).body.position;
        assert!(echo(&w, h).is_some());
        let p = w.players.get_mut(&1).unwrap();
        p.actions.noise.walked = 1.;
        p.construction(w.tick);
        match mode {
            "reconnect" => {
                w.unregister_player(1);
                w.tick();
                assert_eq!(w.tick, 30);
                rx = player(&mut w, 1, HIDDEN);
            }
            "travel" => {
                w.player_command(1, "/tp 32.5 7 39.5");
                w.finish_travel();
                assert_eq!(w.players[&1].character.body.position, [32.5, 7., 39.5]);
            }
            _ => {
                p.hurt(injury::Damage::OutOfWorld);
                w.tick();
                snapshot(&mut rx);
                if mode == "survival" {
                    w.new_character(1, 1);
                    assert_eq!(w.players[&1].character.life.generation, 2);
                    w.input_for_life(
                        1,
                        1,
                        2,
                        PlayerInput {
                            attack: true,
                            ..Default::default()
                        },
                    )
                    .unwrap();
                }
                w.players.get_mut(&1).unwrap().character.body.position = HIDDEN;
            }
        }
        w.tick();
        snapshot(&mut rx);
        assert_eq!(w.npcs.noise_stats.sources, 0);
        assert_eq!(w.players[&1].actions.noise.walked, 0.);
        assert_eq!(echo(&w, h), None);
        assert!((w.npcs.npc(h).body.position[2] - before[2]).abs() < 0.001);
    }
}

#[test]
fn echo_is_not_archived_or_inherited_by_a_reused_slot() {
    let (mut w, h, mut rx) = arena();
    swing(&mut w, 1, 1);
    w.tick();
    snapshot(&mut rx);
    assert!(echo(&w, h).is_some());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sound.bin");
    w.save(&path).unwrap();
    let mut loaded = VoxelWorld::load(&path).unwrap();
    let restored = loaded.npcs.handles()[0];
    let mut rx = player(&mut loaded, 1, HIDDEN);
    loaded.tick();
    snapshot(&mut rx);
    assert!(echo(&loaded, restored).is_none());
    w.npcs.despawn(h);
    let new = w.spawn_test_npc(1, ORIGIN);
    assert!(echo(&w, new).is_none());
}

#[test]
fn off_phase_outer_listener_remembers_until_due_and_expires_on_wake() {
    let (mut w, h, mut rx) = arena();
    let far = [15.5, 7., 34.5];
    for x in 14..=32 {
        w.terrain.set([x, 6, 34], STONE);
        for y in 7..=9 {
            w.terrain.set([x, y, 34], AIR);
        }
    }
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.position = far;
    p.construction(w.tick);
    assert_ne!(
        u64::from(w.npcs.npc(h).actor.id) % PERIOD,
        (w.tick + 1) % PERIOD
    );
    for i in 0..PERIOD {
        w.tick();
        snapshot(&mut rx);
        assert_eq!(echo(&w, h).unwrap().1, far);
        if i == 0 {
            assert_eq!(w.npcs.npc(h).body.position, ORIGIN);
        }
    }
    let pos = w.npcs.npc(h).body.position;
    assert!(pos[0] < ORIGIN[0] - 0.04);
    w.players.get_mut(&1).unwrap().character.body.position = [1., 50., 1.];
    w.tick += LIFETIME;
    w.restart_inline_after_skip();
    w.tick();
    snapshot(&mut rx);
    assert_eq!(pos, w.npcs.npc(h).body.position);
    w.players.get_mut(&1).unwrap().character.body.position = HIDDEN;
    w.tick();
    snapshot(&mut rx);
    assert!(echo(&w, h).is_none());
    assert!((pos[0] - w.npcs.npc(h).body.position[0]).abs() < 0.001);
}

#[test]
fn airborne_action_has_a_ground_goal_and_blocked_echo_times_out() {
    let (mut w, h, mut rx) = arena();
    w.players.get_mut(&1).unwrap().character.body.position[1] = 9.;
    swing(&mut w, 1, 1);
    w.tick();
    snapshot(&mut rx);
    assert_eq!(echo(&w, h).unwrap().1, HIDDEN);
    w.tick += LIFETIME - 2;
    w.restart_inline_after_skip();
    w.tick();
    snapshot(&mut rx);
    assert!(echo(&w, h).is_some());
    w.tick();
    snapshot(&mut rx);
    assert!(echo(&w, h).is_none());
}

#[test]
fn dense_windows_rotate_and_far_vertical_candidates_stay_asleep() {
    let (mut w, _, mut rx) = arena();
    w.npcs.clear();
    // One horizontal bucket, more out-of-range occupants than the scan cap.
    // Screen the upper tiers too, so sight does not supersede hearing.
    for x in 25..41 {
        for y in 10..=15 {
            w.terrain.set([x, y, 36], STONE);
        }
    }
    let sky = [32.5, 80., 34.5];
    let mut high = Vec::new();
    for i in 0..CANDIDATES as u32 {
        high.push(w.spawn_test_npc(i, sky));
    }
    let crowd: Vec<_> = (0..150)
        .map(|i| {
            w.spawn_test_npc(
                i + 1000,
                [
                    32.4 + (i % 5) as f32 * 0.7,
                    7. + (i / 25) as f32 * 2.,
                    32.2 + (i / 5 % 5) as f32 * 0.6,
                ],
            )
        })
        .collect();
    for i in 0..3 {
        w.players.get_mut(&1).unwrap().construction(w.tick);
        w.tick();
        snapshot(&mut rx);
        let stats = &w.npcs.noise_stats;
        assert_eq!(stats.listeners, [0, 128, 22][i]);
        assert!(stats.candidates <= CANDIDATES);
        assert_eq!(stats.heard, stats.listeners);
    }
    for h in high {
        assert_eq!(w.npcs.npc(h).body.position, sky);
        assert!(echo(&w, h).is_none());
    }
    assert!(crowd.iter().all(|&h| echo(&w, h).is_some()));
}

#[test]
fn overload_limits_pending_age_and_rotates_players() {
    let (mut w, h, rx) = arena();
    let mut clients = vec![rx];
    for id in 2..=16 {
        clients.push(player(
            &mut w,
            id,
            [25.5 + (id % 8) as f32, 7., 40.5 + (id / 8) as f32],
        ));
    }
    for id in 1..=16 {
        swing(&mut w, id, 1);
    }
    for step in 0..2 {
        w.tick();
        for rx in &mut clients {
            snapshot(rx);
        }
        assert_eq!(w.npcs.noise_stats.sources, SOURCES);
        assert_eq!(w.npcs.last_emitter, [8, 16][step]);
    }
    assert!(echo(&w, h).is_some());
    for p in w.players.values_mut() {
        for _ in 0..8 {
            p.construction(w.tick);
        }
        assert_eq!(p.pending_sounds(), BACKLOG);
    }
    w.tick += PERIOD - 1;
    w.restart_inline_after_skip();
    w.tick();
    assert_eq!(w.npcs.noise_stats.sources, 0);
    assert!(w.players.values().all(|p| p.pending_sounds() == 0));
}

#[test]
fn queue_evicts_the_oldest_and_expires_exactly_at_the_period() {
    let (mut w, _, _rx) = arena();
    let p = w.players.get_mut(&1).unwrap();
    for tick in 1..=5 {
        p.swing(tick);
    }
    assert_eq!(p.pending_sounds(), 4);
    assert_eq!(p.actions.noise.pop().0.tick, 2);
    p.actions.noise.retain_fresh(3 + PERIOD);
    assert_eq!(p.actions.noise.pop().0.tick, 4);
    assert_eq!(p.actions.noise.pop().0.tick, 5);
    assert_eq!(p.pending_sounds(), 0);
}

#[test]
fn backlogged_emitters_take_one_turn_each_before_wrapping() {
    let (mut w, _, _rx) = arena();
    let _b = player(&mut w, 2, [34.5, 7., 38.5]);
    let _c = player(&mut w, 3, [36.5, 7., 38.5]);
    w.npcs.clear();
    w.npcs.last_emitter = 1;
    for p in w.players.values_mut() {
        for _ in 0..BACKLOG {
            p.swing(w.tick);
        }
    }
    w.npcs.listen(&mut w.players, &w.terrain, w.tick);
    assert_eq!(w.npcs.noise_stats.sources, 8);
    assert_eq!(w.npcs.noise_stats.reads, 0);
    assert_eq!(w.npcs.last_emitter, 3);
    assert_eq!(
        [1, 2, 3].map(|id| w.players[&id].pending_sounds()),
        [2, 1, 1]
    );
    w.npcs.listen(&mut w.players, &w.terrain, w.tick + 1);
    assert_eq!(w.npcs.noise_stats.sources, 4);
    assert_eq!(w.npcs.last_emitter, 1);
    assert!(w.players.values().all(|p| p.pending_sounds() == 0));
}

#[test]
fn full_bucket_counts_vertical_misses_and_wraps_in_the_final_window() {
    let (mut w, _, _rx) = arena();
    w.npcs.clear();
    let audible = [32.5, 7., 37.5];
    let first = w.spawn_test_npc(0, audible);
    let last_id = crate::entity_data::MAX_ENTITIES as u32 - 1;
    for id in 1..last_id {
        w.spawn_test_npc(id, [32.5, 80., 37.5]);
    }
    let last = w.spawn_test_npc(last_id, audible);
    // Scan without movement or collision work. The last window includes
    // both ends of the bucket, with two distinct listeners in one ear cell.
    let windows = u64::from(last_id) / 512 + 1;
    for tick in 1..=windows {
        w.players.get_mut(&1).unwrap().construction(tick);
        w.npcs.listen(&mut w.players, &w.terrain, tick);
        let stats = &w.npcs.noise_stats;
        assert_eq!(stats.candidates, 512);
        if tick < windows {
            assert_eq!(stats.heard, usize::from(tick == 1));
            assert_eq!(echo(&w, last), None);
        } else {
            assert_eq!((stats.listeners, stats.heard), (2, 2));
            for handle in [first, last] {
                assert_eq!(echo(&w, handle), Some((1, HIDDEN, tick, 20)));
            }
        }
    }
}

#[test]
fn dense_listener_windows_rotate_independently_for_each_action() {
    let (mut w, _, _rx) = arena();
    w.npcs.clear();
    let crowd: Vec<_> = (0..=acoustics::MAX_LISTENERS)
        .map(|i| w.spawn_test_npc(i as u32, [32.5, 7., 37.5]))
        .collect();
    let first = crowd[0];
    let last = *crowd.last().unwrap();
    for (tick, strength) in [(1, 20), (2, 14), (3, 6), (4, 20)] {
        let p = w.players.get_mut(&1).unwrap();
        p.actions.flying = false;
        p.character.body.grounded = true;
        match tick {
            1 | 4 => p.construction(tick),
            2 => p.swing(tick),
            _ => p.footsteps([31.25, 7., 38.5], true, tick),
        }
        w.npcs.listen(&mut w.players, &w.terrain, tick);
        let stats = &w.npcs.noise_stats;
        assert_eq!(
            (stats.candidates, stats.listeners, stats.heard),
            (128, 128, 128)
        );
        let arrival = Some((1, HIDDEN, tick, strength));
        assert_eq!(echo(&w, first), arrival);
        assert_eq!(echo(&w, last), if tick == 4 { arrival } else { None });
    }
}

#[test]
fn cutoff_keeps_resolved_arrivals_and_rotations_but_consumes_the_sound() {
    let (mut w, far, _rx) = arena();
    let near = w.spawn_test_npc(2, [32.5, 7., 37.5]);
    w.npcs.last_emitter = 9;
    let p = w.players.get_mut(&1).unwrap();
    p.construction(10);
    p.construction(11);
    // One read to project the flying builder, one for the origin and
    // one for the nearest ear. The farther ear remains unresolved.
    let mut stats = Stats {
        reads: READS - 3,
        ..Default::default()
    };
    w.npcs.listen_to(1, p, &w.terrain, &mut stats);
    assert_eq!((stats.reads, stats.exhausted), (16_384, 1));
    assert_eq!((stats.sources, stats.listeners, stats.heard), (1, 2, 1));
    assert_eq!(w.npcs.last_emitter, 9);
    assert_eq!(p.pending_sounds(), 1);
    let (next, cursor) = p.actions.noise.pop();
    assert_eq!((next.tick, *cursor), (11, 0));
    assert_eq!(echo(&w, near), Some((1, HIDDEN, 10, 20)));
    assert_eq!(echo(&w, far), None);

    // Spending the final read on a complete wave advances both rotations.
    w.npcs.despawn(far);
    let p = w.players.get_mut(&1).unwrap();
    p.construction(12);
    p.construction(13);
    let mut stats = Stats {
        reads: READS - 3,
        ..Default::default()
    };
    w.npcs.listen_to(1, p, &w.terrain, &mut stats);
    assert_eq!((stats.reads, stats.exhausted), (READS, 0));
    assert_eq!(w.npcs.last_emitter, 1);
    assert_eq!(*p.actions.noise.pop().1, 1);
    assert_eq!(echo(&w, near), Some((1, HIDDEN, 12, 20)));
}

#[test]
fn hearing_load_profile() {
    // Synthetic burst at the production emission boundary. 16 builders, 128
    // outer listeners, with and without a tall barrier. Include real tick,
    // collision, sight and all 16 live snapshot constructions in the timing.
    for blocked in [false, true] {
        let mut w = VoxelWorld::fixture(42);
        w.npcs.clear();
        for x in 10i32..=54 {
            for z in 12i32..=56 {
                w.terrain.set([x, 6, z], STONE);
                for y in 7..=14 {
                    let wall = (x - 31).abs().max((z - 34).abs()) == 8;
                    w.terrain
                        .set([x, y, z], if blocked && wall { STONE } else { AIR });
                }
            }
        }
        let mut clients: Vec<_> = (0..16)
            .map(|i| {
                player(
                    &mut w,
                    i + 1,
                    [30.1 + (i % 4) as f32 * 0.7, 7., 33.1 + (i / 4) as f32 * 0.7],
                )
            })
            .collect();
        for i in 0..128 {
            let r = 17.7 + (i % 4) as f32 * 0.7;
            let side = (i / 4 % 8) as f32 * 0.7 - 2.45;
            let (dx, dz) = [(r, side), (-r, side), (side, r), (side, -r)][i as usize / 32];
            w.spawn_test_npc(i, [31.2 + dx, 7., 34.2 + dz]);
        }
        let mut times = vec![];
        let mut totals = Stats::default();
        let mut peak = 0;
        for _ in 0..24 {
            for p in w.players.values_mut() {
                p.construction(w.tick);
            }
            let began = Instant::now();
            w.tick();
            times.push(began.elapsed().as_micros());
            for rx in &mut clients {
                snapshot(rx);
            }
            let stats = &w.npcs.noise_stats;
            assert!(stats.sources <= SOURCES && stats.reads <= READS);
            assert!(stats.listeners <= stats.sources * acoustics::MAX_LISTENERS);
            assert!(stats.candidates <= stats.sources * CANDIDATES);
            peak = peak.max(stats.reads);
            totals.reads += stats.reads;
            totals.sources += stats.sources;
            totals.listeners += stats.listeners;
            totals.candidates += stats.candidates;
            totals.heard += stats.heard;
            totals.exhausted += stats.exhausted;
        }
        times.sort_unstable();
        eprintln!(
            "blocked={blocked} ticks=24 {totals:?} peak_reads={peak} us p50={} p95={} peak={}",
            times[11], times[22], times[23]
        );
        if blocked {
            assert_eq!(peak, READS);
            assert!(totals.exhausted > 0);
            assert_eq!(totals.heard, 0);
        } else {
            assert_eq!(totals.sources, 24 * SOURCES);
            assert!(totals.heard > 0);
        }
    }
}
