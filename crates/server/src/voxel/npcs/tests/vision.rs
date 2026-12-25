use super::*;

const START: [f32; 3] = [32.5, 7., 34.5];
const EAST: [f32; 3] = [36.5, 7., 34.5];
const HIDDEN: [f32; 3] = [32.5, 7., 38.5];

#[test]
fn furniture_device_floor_and_unknown_section_occlude_real_ticks() {
    for barrier in ["cabinet", "tank", "floor", "unknown"] {
        let (mut w, h, mut rx) = arena();
        let target = match barrier {
            "cabinet" => {
                w.terrain.set(
                    [34, 8, 34],
                    FurnitureKind::Cabinet.block(FurnitureFacing::PosZ),
                );
                [36.5, 7.5, 34.5]
            }
            "tank" => {
                w.terrain.equipment.insert(
                    1,
                    Equipment {
                        id: 1,
                        revision: 0,
                        kind: EquipmentKind::Tank,
                        origin: [34, 7, 34],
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
                    },
                );
                EAST
            }
            "floor" => {
                w.terrain.set([32, 9, 34], STONE);
                [32.5, 10., 34.5]
            }
            _ => {
                w.terrain.blocks.remove(&[16, 0, 32]).unwrap();
                [30.5, 7., 30.5]
            }
        };
        w.players.get_mut(&1).unwrap().character.body.position = target;
        w.npcs.update(h, |npc| npc.actor.yaw = 0.72);
        assert!(
            !clear_line_grid(chest(START), chest(target), &w.terrain),
            "{barrier}"
        );
        w.tick();
        assert_eq!(snapshot(&mut rx).actors[1].yaw, 0.72);
        assert_eq!(remembered(&w, h), None, "{barrier}");
    }
}

fn arena() -> (VoxelWorld, Entity, mpsc::Receiver<ServerMessage>) {
    let mut w = VoxelWorld::fixture(42);
    w.npcs.clear();
    let npc = w.spawn_test_npc(1, START);
    let rx = player(&mut w, 1, EAST);
    for x in 28..=40 {
        for y in 7..=9 {
            w.terrain.set([x, y, 36], STONE);
        }
    }
    (w, npc, rx)
}

fn remembered(w: &VoxelWorld, h: Entity) -> Option<(u32, [f32; 3], u64)> {
    w.npcs
        .world
        .get::<&Option<Sighting>>(h)
        .unwrap()
        .as_ref()
        .map(|last| (last.player, last.point, last.tick))
}

#[test]
fn hidden_strafing_does_not_steer_investigation_or_refresh_memory() {
    let (mut w, h, mut rx) = arena();
    w.tick();
    let first = snapshot(&mut rx).actors[1].clone();
    assert_eq!(remembered(&w, h), Some((1, EAST, 1)));
    w.players.get_mut(&1).unwrap().character.body.position = HIDDEN;
    let mut prev = first.position;
    for seq in 1..=100 {
        w.input(
            1,
            seq,
            PlayerInput {
                strafe: if seq <= 50 { 0.4 } else { -0.4 },
                ..Default::default()
            },
        )
        .unwrap();
        w.tick();
        let s = snapshot(&mut rx);
        if seq == 50 {
            assert!(s.body.position[0] > HIDDEN[0] + 2.);
        }
        let actor = &s.actors[1];
        assert!((actor.yaw - first.yaw).abs() < 0.001);
        assert!((actor.position[2] - START[2]).abs() < 0.001);
        if distance(prev, EAST) > ARRIVAL {
            assert!(actor.position[0] > prev[0]);
            assert_eq!(remembered(&w, h), Some((1, EAST, 1)));
        } else {
            assert!((actor.position[0] - prev[0]).abs() < 0.001);
            assert_eq!(remembered(&w, h), None);
        }
        prev = actor.position;
    }
    assert!(distance(prev, EAST) <= ARRIVAL);
    assert_eq!(w.npcs.npc(h).attack_tick, 0);
}

#[test]
fn range_exit_expires_by_simulation_time_even_across_sleep() {
    for sleep in [false, true] {
        let (mut w, h, mut rx) = arena();
        w.players.get_mut(&1).unwrap().character.body.position = [44.5, 7., 34.5];
        w.tick();
        let seen = snapshot(&mut rx).actors[1].clone();
        // Keep one living player to advance world time, outside sight or outside scheduling.
        w.players.get_mut(&1).unwrap().character.body.position = if sleep {
            [1., 24., 1.]
        } else {
            [34.5, 20.1, 34.5]
        };
        for _ in 1..MEMORY_TICKS {
            w.tick();
            snapshot(&mut rx);
        }
        let before = w.npcs.npc(h).actor.clone();
        if sleep {
            assert_eq!(seen, before);
        } else {
            assert!(before.position[0] > seen.position[0] + 5.);
        }
        assert_eq!(remembered(&w, h).unwrap().2, 1);
        w.players.get_mut(&1).unwrap().character.body.position = HIDDEN;
        w.tick();
        let idle = snapshot(&mut rx).actors[1].clone();
        assert_eq!(remembered(&w, h), None);
        assert!((idle.position[0] - before.position[0]).abs() < 0.001);
        assert_eq!(idle.yaw, before.yaw);
    }
}

#[test]
fn visible_replacement_and_reacquisition_supersede_old_point_immediately() {
    let (mut w, h, mut rx) = arena();
    w.tick();
    snapshot(&mut rx);
    w.players.get_mut(&1).unwrap().character.body.position = HIDDEN;
    w.tick();
    let last = snapshot(&mut rx).actors[1].position;
    let west = [26.5, 7., 34.5];
    let mut b = player(&mut w, 2, west);
    w.tick();
    assert_eq!(remembered(&w, h), Some((2, west, 3)));
    assert!(snapshot(&mut b).actors[2].position[0] < last[0]);
    w.players.get_mut(&1).unwrap().character.body.position = EAST;
    w.tick();
    assert_eq!(remembered(&w, h), Some((1, EAST, 4)));
    assert!(snapshot(&mut b).actors[2].position[0] >= last[0] - 0.001);
}

#[test]
fn close_wall_rechecks_sight_and_never_attacks_a_memory() {
    let (mut w, h, mut rx) = arena();
    w.npcs.update(h, |n| n.body.position = [32.64, 7., 34.5]);
    w.players.get_mut(&1).unwrap().character.body.position = [34.31, 7., 34.5];
    w.tick = 28;
    w.tick();
    assert_eq!(snapshot(&mut rx).hp, 100);
    assert!(remembered(&w, h).is_some());
    w.terrain.set([33, 7, 34], STONE);
    w.terrain.set([33, 8, 34], STONE);
    // Enclose the attacker so the full cooldown is spent within melee range.
    for [x, z] in [[31, 34], [32, 33], [32, 35]] {
        w.terrain.set([x, 7, z], STONE);
    }
    for _ in 0..31 {
        let origin = w.npcs.npc(h).body.position;
        let target = w.players[&1].character.body.position;
        assert!(distance(origin, target) < 1.65);
        assert!(!clear_line_grid(chest(origin), chest(target), &w.terrain));
        w.tick();
        assert_eq!(snapshot(&mut rx).hp, 100);
    }
    assert_eq!(w.npcs.npc(h).attack_tick, 0);
    w.terrain.set([33, 7, 34], AIR);
    w.terrain.set([33, 8, 34], AIR);
    w.tick();
    assert_eq!(snapshot(&mut rx).hp, 96);
    for _ in 1..30 {
        w.tick();
        assert_eq!(snapshot(&mut rx).hp, 96);
    }
    w.tick();
    assert_eq!(snapshot(&mut rx).hp, 92);
}

#[test]
fn lethal_hit_stops_later_attackers_in_the_same_scheduled_pass() {
    let (mut w, h, mut rx) = arena();
    w.tick = 28;
    w.tick();
    let before = snapshot(&mut rx).actors[1].clone();
    assert!(remembered(&w, h).is_some());
    w.players.get_mut(&1).unwrap().character.hp = 4;
    let killer = w.spawn_test_npc(0, [36.5, 7., 33.5]);
    w.tick();
    assert_eq!(w.npcs.npc(killer).attack_tick, 30);
    assert_eq!(remembered(&w, h), None);
    assert!((w.npcs.npc(h).actor.position[0] - before.position[0]).abs() < 0.001);
    assert_eq!(snapshot(&mut rx).hp, 100);
}

#[test]
fn old_body_cannot_be_followed_after_death_reconnect_or_travel() {
    for transition in ["sandbox", "survival", "reconnect", "travel"] {
        let (mut w, h, mut rx) = arena();
        if transition == "survival" {
            rx = crate::voxel::npcs::tests::survival_peer(&mut w);
        }
        w.tick();
        let seen = snapshot(&mut rx).actors[1].clone();
        match transition {
            "reconnect" => {
                w.unregister_player(1);
                rx = player(&mut w, 1, HIDDEN);
            }
            "travel" => {
                w.player_command(1, "/tp 32.5 7 38.5");
                w.finish_travel();
                assert_eq!(w.players[&1].character.body.position, HIDDEN);
            }
            _ => {
                w.players
                    .get_mut(&1)
                    .unwrap()
                    .hurt(injury::Damage::OutOfWorld);
                w.tick();
                snapshot(&mut rx);
                if transition == "survival" {
                    assert!(w.awaiting_successor(1));
                    w.new_character(1, 1);
                    assert_eq!(w.players[&1].character.life.generation, 2);
                }
                assert_eq!(w.players[&1].character.hp, 100);
                w.players.get_mut(&1).unwrap().character.body.position = HIDDEN;
            }
        }
        w.tick();
        let idle = snapshot(&mut rx).actors[1].clone();
        assert!(
            (idle.position[0] - seen.position[0]).abs() < 0.001,
            "{transition}"
        );
        assert_eq!(remembered(&w, h), None, "{transition}");
    }
}

#[test]
fn active_sighting_is_not_archived_or_inherited_by_reused_slot() {
    let (mut w, h, mut rx) = arena();
    w.tick();
    snapshot(&mut rx);
    assert!(remembered(&w, h).is_some());
    let facts = w.captured_entities().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r4-b");
    std::fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = dir.path().join("world3d.bin");
    w.save(&path).unwrap();
    let mut loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(facts, loaded.captured_entities().unwrap());
    let restored = loaded.npcs.handles()[0];
    assert_eq!(remembered(&loaded, restored), None);
    let mut observer = player(&mut loaded, 1, HIDDEN);
    loaded.tick();
    let idle = snapshot(&mut observer).actors[1].clone();
    assert!((idle.position[0] - w.npcs.npc(h).actor.position[0]).abs() < 0.001);
    w.npcs.despawn(h);
    let fresh = w.spawn_test_npc(1, START);
    assert_eq!(remembered(&w, fresh), None);
}
