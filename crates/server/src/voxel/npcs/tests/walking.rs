//! Exercise the actual scheduled pass, shared controller and snapshot boundary.
use super::*;
use crate::voxel::navigation::Failure;
use exa_simulation::overlaps_grid;

type Feet = [f32; 3];
const START: Feet = [32.5, 20., 34.5];
const EAST: Feet = [38.5, 20., 34.5];

struct Arena {
    w: VoxelWorld,
    h: Entity,
    rx: mpsc::Receiver<ServerMessage>,
    totals: steering::Stats,
}

impl Arena {
    fn new(start: Feet, player_pos: Feet) -> Self {
        let mut w = VoxelWorld::fixture(42);
        w.npcs.clear();
        // Raised island with no alternate route through the fixture below.
        for x in 26..=40 {
            for z in 28..=40 {
                w.terrain.set([x, 19, z], STONE);
            }
        }
        let h = w.spawn_test_npc(1, start);
        let rx = player(&mut w, 1, player_pos);
        w.tick = 29;
        Self {
            w,
            h,
            rx,
            totals: Default::default(),
        }
    }

    fn pos(&self) -> Feet {
        self.w.npcs.npc(self.h).body.position
    }

    fn tick(&mut self) -> Feet {
        let before = self.pos();
        self.w.tick();
        self.totals.record(&self.w.npcs.routes);
        let p = self.pos();
        let s = snapshot(&mut self.rx);
        let npc = self.w.npcs.npc(self.h);
        assert_eq!(
            s.actors.iter().find(|a| a.id == npc.actor.id),
            Some(&npc.actor)
        );
        assert!(consistent(&self.w.npcs));
        assert!(!overlaps_grid(p, &self.w.terrain), "{before:?} -> {p:?}");
        assert!((p[0] - before[0]).hypot(p[2] - before[2]) < 0.05);
        p
    }

    fn swing(&mut self) {
        self.w
            .input(
                1,
                1,
                PlayerInput {
                    attack: true,
                    ..Default::default()
                },
            )
            .unwrap();
    }

    fn hide(&mut self) {
        self.w.players.get_mut(&1).unwrap().character.body.position = [34., 34., 34.];
    }

    fn wall(&mut self, x: i32, z: i32, block: u8) {
        for y in 20..=22 {
            self.w.terrain.set([x, y, z], block);
        }
    }

    fn seen(&self) -> bool {
        self.w
            .npcs
            .world
            .get::<&Option<Sighting>>(self.h)
            .unwrap()
            .is_some()
    }

    fn searched(&self) -> bool {
        self.w.npcs.world.get::<&Steering>(self.h).unwrap().searched
    }
}

#[test]
fn flat_pursuit_keeps_speed_yaw_stop_and_cooldown_without_search() {
    let mut a = Arena::new(START, EAST);
    let p = a.tick();
    assert!((p[0] - START[0] - 0.32 * exa_simulation::SPEED * exa_simulation::DT).abs() < 0.001);
    for _ in 0..110 {
        a.tick();
    }
    let stop = a.pos();
    assert!((1.20..=1.25).contains(&distance(stop, EAST)));
    let first = a.w.npcs.npc(a.h).attack_tick;
    assert_eq!(a.w.players[&1].character.hp, 96);
    while a.w.tick < first + 30 {
        assert_eq!(a.w.players[&1].character.hp, 96);
        assert_eq!(a.tick(), stop);
    }
    assert_eq!(a.w.players[&1].character.hp, 92);
    assert!((a.w.npcs.npc(a.h).actor.yaw - std::f32::consts::FRAC_PI_2).abs() < 0.001);
    assert_eq!(a.totals.requests, 0);
}

#[test]
fn unheard_motion_cannot_redirect_a_swing_detour_through_a_single_door() {
    let point = [35.9, 20., 34.1];
    for stay in [true, false] {
        let mut a = Arena::new(START, point);
        // Closed on three sides. Only a one-cell west door leads out.
        for z in 32..=36 {
            a.wall(33, z, STONE);
            if z != 34 {
                a.wall(30, z, STONE);
            }
        }
        for x in 30..=33 {
            a.wall(x, 32, STONE);
            a.wall(x, 36, STONE);
        }
        a.swing();
        assert!(a.tick()[0] < START[0]);
        assert!(!a.seen() && a.searched());
        if !stay {
            a.hide();
        }
        let mut west = false;
        let mut around = false;
        for _ in 0..500 {
            let p = a.tick();
            west |= p[0] < 30.;
            around |= west && (p[2] - 34.5).abs() > 2.8;
            if !a.seen() {
                assert_eq!(a.w.players[&1].character.hp, 100);
                assert_eq!(a.w.npcs.npc(a.h).attack_tick, 0);
            } else {
                assert!(stay && around);
            }
            if a.w.players[&1].character.hp < 100 || distance(p, point) <= ARRIVAL {
                break;
            }
        }
        assert!(around);
        assert!(a.totals.requests <= 3);
        if stay {
            assert!(a.seen());
            assert_eq!(a.w.players[&1].character.hp, 96);
            assert!(distance(a.pos(), point) < 1.65);
        } else {
            let end = a.pos();
            assert!(distance(end, point) <= ARRIVAL, "{end:?} {:?}", a.totals);
            assert_eq!(a.tick(), end);
            assert!(!a.searched());
        }
    }
}

#[test]
fn last_sighting_detours_to_original_point_or_expires_mid_route() {
    for long in [false, true] {
        let point = [34.5, 20., 34.5];
        let mut a = Arena::new(START, point);
        a.tick();
        assert!(a.seen());
        a.hide();
        a.wall(33, 34, STONE);
        if long {
            for z in 31..=37 {
                a.wall(33, z, STONE);
            }
        }
        let mut side = false;
        for _ in 1..MEMORY_TICKS {
            let p = a.tick();
            side |= (p[2] - 34.5).abs() > 0.9;
            assert_eq!(a.w.players[&1].character.hp, 100);
        }
        assert!(side);
        assert_eq!(a.seen(), long);
        let end = a.pos();
        assert_eq!(distance(end, point) > ARRIVAL, long);
        assert_eq!(a.tick(), end);
        assert!(!a.seen() && !a.searched());
    }
}

#[test]
fn route_rechecks_a_new_cabinet_and_replans_through_the_other_gap() {
    let mut a = Arena::new(START, EAST);
    for z in 28..=40 {
        if ![32, 36].contains(&z) {
            a.wall(33, z, STONE);
        }
    }
    a.swing();
    for _ in 0..14 {
        a.tick();
    }
    assert!(a.pos()[2] < 34.);
    a.w.terrain.set(
        [33, 20, 32],
        FurnitureKind::Cabinet.block(FurnitureFacing::PosZ),
    );
    let mut crossed = false;
    for _ in 0..320 {
        let [x, _, z] = a.tick();
        if (33.2..=33.8).contains(&x) {
            assert!((36.3..36.7).contains(&z));
            crossed = true;
        }
        if a.w.players[&1].character.hp < 100 {
            break;
        }
    }
    assert!(
        crossed && a.totals.replans >= 1,
        "{:?} {:?}",
        a.pos(),
        a.totals
    );
    assert_eq!(a.w.players[&1].character.hp, 96);
}

#[test]
fn real_treads_and_narrow_lane_walk_both_ways() {
    for reverse in [false, true] {
        let high = [38.5, 21., 34.5];
        let (start, end) = if reverse {
            (high, START)
        } else {
            (START, high)
        };
        let mut a = Arena::new(start, end);
        for x in 31..=39 {
            for z in [33, 35] {
                a.wall(x, z, STONE);
            }
        }
        a.w.terrain.set([35, 20, 34], ROAD_STEP + 3);
        for x in 36..=39 {
            a.w.terrain.set([x, 20, 34], PLANK);
        }
        let mut tread = false;
        for _ in 0..200 {
            let [_, y, z] = a.tick();
            tread |= (y - 20.5).abs() < 0.02;
            assert!((z - 34.5).abs() < 0.03);
            if distance(a.pos(), end) <= 1.25 {
                break;
            }
        }
        assert!(
            tread && distance(a.pos(), end) <= 1.25,
            "reverse={reverse} {:?} {:?}",
            a.pos(),
            a.totals
        );
        assert_eq!(a.totals.requests, 1);
        assert!(a.w.players[&1].character.hp < 100);
    }
}

#[test]
fn sealed_cliff_and_full_riser_wait_for_a_real_opening() {
    for cliff in [false, true] {
        let mut a = Arena::new(START, EAST);
        for z in 28..=40 {
            if cliff {
                a.w.terrain.set([34, 19, z], AIR);
            } else {
                a.w.terrain.set([34, 20, z], STONE);
            }
        }
        for _ in 0..75 {
            let [x, y, _] = a.tick();
            assert!(x < 34. && y >= 20.);
        }
        assert!(
            (1..=3).contains(&a.totals.failures[Failure::NoRoute as usize]),
            "{:?}",
            a.totals
        );
        a.w.terrain.set([34, 19, 34], STONE);
        a.w.terrain.set([34, 20, 34], AIR);
        for _ in 0..140 {
            a.tick();
        }
        assert!((a.pos()[1] - 20.).abs() < 0.01);
        assert!(distance(a.pos(), EAST) <= 1.25);
    }
}

#[test]
fn blocked_by_an_actor_yields_then_recovers_without_passing_through() {
    let mut a = Arena::new([36.5, 20., 34.5], EAST);
    let blocker = a.w.spawn_test_npc(2, [37.3, 20., 34.5]);
    let mut paused = 0;
    for _ in 0..45 {
        let prev = a.pos();
        let p = a.tick();
        assert!(
            a.w.npcs.npc(blocker).body.position[0] - p[0] >= 2. * exa_simulation::RADIUS - 0.001
        );
        if p == prev {
            paused += 1;
        }
    }
    assert!(paused > 15 && (1..=3).contains(&a.totals.requests));
    assert_eq!(a.w.npcs.npc(a.h).attack_tick, 0);
    a.w.npcs.despawn(blocker);
    for _ in 0..60 {
        a.tick();
    }
    assert!(distance(a.pos(), EAST) <= 1.25);
    assert!(a.w.npcs.npc(a.h).attack_tick > 0);
}

#[test]
fn a_device_inserted_during_a_detour_blocks_the_planned_segment() {
    let mut a = Arena::new(START, EAST);
    for z in 28..=40 {
        if ![31, 32, 36].contains(&z) {
            a.wall(33, z, STONE);
        }
    }
    a.swing();
    for _ in 0..15 {
        a.tick();
    }
    assert!(a.pos()[2] < 34.);
    a.w.terrain.equipment.insert(1, tank([33, 20, 31]));
    let mut crossed = false;
    for _ in 0..310 {
        let [x, _, z] = a.tick();
        if (33.3..33.7).contains(&x) {
            assert!((z - 36.5).abs() < 0.1);
            crossed = true;
        }
        if a.w.players[&1].character.hp < 100 {
            break;
        }
    }
    assert!(crossed && a.totals.replans > 0);
    assert_eq!(a.w.players[&1].character.hp, 96);
}

#[test]
fn visible_drift_retargets_at_three_quarters_from_the_planned_point() {
    let mut a = Arena::new(START, EAST);
    a.w.terrain.set([33, 20, 34], STONE);
    a.tick();
    assert!(a.searched());
    a.w.terrain.set([33, 20, 34], AIR);
    for step in 1..=3 {
        a.w.players.get_mut(&1).unwrap().character.body.position[0] += 0.25;
        let before = a.pos();
        let after = a.tick();
        assert_eq!(a.searched(), step < 3);
        assert_eq!(after[0] > before[0], step == 3);
    }
    assert_eq!(a.totals.requests, 1);
}

#[test]
fn changed_target_and_new_body_do_not_use_the_old_turn() {
    for replacement in [false, true] {
        let mut a = Arena::new(START, EAST);
        // Low wall blocks the body but not the chest ray.
        a.w.terrain.set([33, 20, 34], STONE);
        for _ in 0..8 {
            a.tick();
        }
        assert!(a.seen() && a.searched());
        let before = a.pos();
        if replacement {
            a.w.unregister_player(1);
            a.rx = player(&mut a.w, 1, EAST);
            a.w.terrain.set([33, 20, 34], AIR);
        } else {
            a.w.players.get_mut(&1).unwrap().character.body.position = [28.5, 20., 35.5];
        }
        let p = a.tick();
        assert_eq!(p[0] > before[0], replacement);
        assert!(p[2] > before[2]);
        assert!(!a.searched());
    }
}

#[test]
fn omitted_column_invalidates_the_route_without_generating_it() {
    let mut a = Arena::new([30.5, 20., 34.5], EAST);
    a.wall(31, 34, STONE);
    a.swing();
    a.tick();
    assert!(a.searched());
    a.w.players.get_mut(&1).unwrap().character.body.position = [30.5, 34., 34.5];
    a.w.terrain.unload_column([2, 2]);
    let columns = a.w.terrain.columns();
    for _ in 0..110 {
        let p = a.tick();
        assert!(p[0] < 32. && p[1] >= 20.);
    }
    assert!(a.totals.failures[Failure::InvalidEndpoint as usize] > 0);
    assert_eq!(a.w.terrain.columns(), columns);
}

#[test]
fn route_is_discarded_on_wake_reopen_and_slot_reuse() {
    let mut a = Arena::new(START, EAST);
    a.w.terrain.set([33, 20, 34], STONE);
    a.tick();
    assert!(a.searched());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("route.bin");
    a.w.save(&path).unwrap();
    let loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(
        loaded.captured_entities().unwrap(),
        a.w.captured_entities().unwrap()
    );
    assert!(
        !loaded
            .npcs
            .world
            .get::<&Steering>(loaded.npcs.handles()[0])
            .unwrap()
            .searched
    );
    let prev = a.pos();
    a.w.players.get_mut(&1).unwrap().character.body.position = [34., 65., 34.];
    for _ in 0..=PERIOD {
        assert_eq!(a.tick(), prev);
    }
    a.w.players.get_mut(&1).unwrap().character.body.position = EAST;
    a.w.terrain.set([33, 20, 34], AIR);
    assert!(a.tick()[0] > prev[0]);
    assert!(!a.searched());
    a.w.terrain.set([33, 20, 34], STONE);
    a.tick();
    assert!(a.searched());
    a.w.npcs.despawn(a.h);
    a.h = a.w.spawn_test_npc(1, START);
    assert!(!a.searched());
}

#[test]
fn air_and_out_of_range_failures_never_move_off_the_platform() {
    let mut a = Arena::new(START, [32.5, 30., 34.5]);
    for _ in 0..60 {
        let p = a.tick();
        assert_eq!(p[0], START[0]);
        assert_eq!(p[2], START[2]);
    }
    assert_eq!(a.totals.failures[Failure::OutOfRange as usize], 2);
}

#[test]
fn crowded_door_and_sealed_platform_profile_rotate_across_all_six_phases() {
    use crate::voxel::navigation::{find_path, Goal, MAX_EXPANSIONS};
    for sealed in [false, true] {
        let mut w = VoxelWorld::fixture(42);
        w.npcs.clear();
        // Force terrain planning for every listener on a half-level deck.
        // More than 384 reachable stances on the closed side.
        for x in 9..=35 {
            for z in 23..=45 {
                if x != 31 || (!sealed && z == 34) {
                    w.terrain.set([x, 20, z], ROAD_LANDING);
                }
            }
        }
        let target = [32.5, 20.5, 34.5];
        let mut rx = player(&mut w, 1, target);
        let p = w.players.get_mut(&1).unwrap();
        p.actions.flying = false;
        p.construction(0);
        let mut handles = Vec::new();
        for i in 0..100 {
            handles
                .push(w.spawn_test_npc(i, [21.5 + (i % 10) as f32, 20.5, 30.5 + (i / 10) as f32]));
        }
        for i in 0..6 {
            handles.push(w.spawn_test_npc(100 + i, [15.5, 20.5, 31.5 + i as f32]));
        }
        let mut totals = steering::Stats::default();
        let mut times = Vec::new();
        let mut peak = (0, 0);
        let mut all_served = None;
        let mut served = vec![false; handles.len()];
        for t in 1..=150 {
            let started = Instant::now();
            w.tick();
            times.push(started.elapsed().as_micros());
            assert_eq!(snapshot(&mut rx).actors.len(), 107);
            let stats = &w.npcs.routes;
            totals.record(stats);
            peak.0 = peak.0.max(stats.requests);
            peak.1 = peak.1.max(stats.expanded);
            if t == 1 {
                assert!(stats.deferred >= 95, "{stats:?}");
            }
            for (done, &h) in served.iter_mut().zip(&handles) {
                *done |= w.npcs.world.get::<&Steering>(h).unwrap().searched;
            }
            if all_served.is_none() && served.iter().all(|done| *done) {
                all_served = Some(t);
            }
        }
        times.sort_unstable();
        eprintln!("door sealed={sealed} ticks=150 served={all_served:?} peak_requests_expanded={peak:?} {totals:?} us p50={} p95={} p99={} peak={}",times[74],times[142],times[148],times[149]);
        assert!(all_served.is_some());
        if sealed {
            assert!(totals.replans > 0);
            assert_eq!(
                totals.requests,
                totals.failures[Failure::Exhausted as usize]
            );
            assert!(handles
                .iter()
                .all(|&h| w.npcs.npc(h).body.position[0] < 31.));
        } else {
            assert_eq!(totals.requests, handles.len());
            assert_eq!(totals.replans, 0);
            assert!(handles
                .iter()
                .any(|&h| w.npcs.npc(h).body.position[0] > 31.));
        }
        let single = || {
            find_path(
                &w.terrain,
                [21.5, 20.5, 30.5],
                Goal::Approach(target),
                MAX_EXPANSIONS,
            )
        };
        let expected = single();
        let mut times = Vec::new();
        for _ in 0..31 {
            let started = Instant::now();
            let result = single();
            times.push(started.elapsed().as_micros());
            assert_eq!(result, expected);
        }
        times.sort_unstable();
        eprintln!(
            "single sealed={sealed} samples=31 {:?} us p50={} p95={} peak={}",
            expected.work, times[15], times[29], times[30]
        );
    }
}

#[test]
fn off_centre_grounded_sound_on_a_half_landing_finishes_after_the_last_waypoint() {
    let point = [35.9, 20.5, 34.1];
    let mut a = Arena::new([32.5, 20.5, 34.5], point);
    for x in 31..=36 {
        for z in 33..=35 {
            a.w.terrain.set([x, 20, z], ROAD_LANDING);
        }
    }
    a.wall(33, 34, STONE);
    a.w.players.get_mut(&1).unwrap().actions.flying = false;
    a.swing();
    a.tick();
    assert!(!a.seen() && a.searched());
    a.w.players.get_mut(&1).unwrap().actions.flying = true;
    a.hide();
    for _ in 0..160 {
        a.tick();
    }
    assert!(
        distance(a.pos(), point) <= ARRIVAL,
        "{:?} {:?}",
        a.pos(),
        a.totals
    );
    assert_eq!(a.totals.requests, 1);
    assert!(!a.searched());
}
