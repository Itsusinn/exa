use super::{column_of, draw, slot, zombie_candidate, DENSITY_PERCENT};
use crate::voxel::*;
use exa_simulation::{overlaps_grid, step_in_grid};
use std::time::Instant;

const KEEP: [i32; 2] = [-25, 12];
const AT: [f32; 3] = [-384.5, 34., 201.5];
const ID: u32 = 0x817e780c;

fn dir() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r4-e2");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

impl VoxelWorld {
    // Recompute from the untouched R3 density fixtures only. They have no
    // player-built chests, edits, actor movement or pre-existing saves.
    pub(in crate::voxel) fn audit_population(&self, label: &str, initial: &BTreeSet<[i32; 2]>) {
        let mut by_column = BTreeMap::<_, Vec<_>>::new();
        for (&[x, _, z], chest) in &self.containers {
            if initial.contains(&column_of(x, z)) {
                continue;
            }
            by_column
                .entry(column_of(x, z))
                .or_default()
                .push(chest.clone());
        }
        let mut gated = 0;
        let mut candidates = 0;
        let spawn = self.spawn_sites[0];
        for (&c, chests) in &by_column {
            gated += usize::from(draw(self.world_seed, slot(c)) % 100 < DENSITY_PERCENT);
            let Some(zombie) = zombie_candidate(self.world_seed, c, &self.terrain, chests, spawn)
            else {
                continue;
            };
            candidates += 1;
            let p = zombie.position;
            let (_, n) = self
                .npcs
                .nearby(p, 0.)
                .find(|(_, n)| n.actor.id == zombie.network_id)
                .unwrap();
            assert_eq!(
                (n.actor.position, n.body.position, n.uuid),
                (p, p, zombie.uuid)
            );
            assert_eq!((n.actor.kind, n.actor.hp, n.actor.max_hp), (1, 30, 30));
            assert!(n.body.grounded && !overlaps_grid(p, &self.terrain));
            assert!((p[0] - spawn[0]).hypot(p[2] - spawn[2]) >= 18.);
            let mut exits = 0;
            for i in 0..4 {
                let mut b = n.body;
                for _ in 0..7 {
                    step_in_grid(
                        &mut b,
                        PlayerInput {
                            forward: 1.,
                            yaw: i as f32 * std::f32::consts::FRAC_PI_2,
                            ..Default::default()
                        },
                        &self.terrain,
                        &[],
                    );
                }
                if b.grounded
                    && distance(p, b.position) > 0.8
                    && (b.position[1] - p[1]).abs() < 0.01
                {
                    exits += 1;
                }
            }
            assert!(exits >= 2, "{p:?}");
            if label == "village/castle" {
                println!(
                    "{} {c:?} {p:?} anchors={:?}",
                    self.world_seed,
                    chests.iter().map(|c| c.position).collect::<Vec<_>>()
                );
            }
        }
        let live = self.npcs.len() - 3;
        println!("{label} seed={} columns={} bootstrap={} anchor_columns={} gated={gated} candidates={candidates} live={live}",self.world_seed,self.terrain.columns().len(),initial.len(),by_column.len());
        assert_eq!(candidates, live as usize);
    }
}

#[test]
fn settlement_load() {
    let mut w = VoxelWorld::new(12345).unwrap();
    let initial = w.terrain.columns();
    let mut cols = BTreeSet::new();
    for [x, z] in VoxelWorld::expedition_stops().into_iter().flatten() {
        let [a, b] = column_of(x, z);
        for i in -3..=3 {
            for j in -3..=3 {
                cols.insert([a + i, b + j]);
            }
        }
    }
    let start = Instant::now();
    for &c in &cols {
        w.ensure_column(c).unwrap();
    }
    let elapsed = start.elapsed();
    let occupancy_visits = w.npcs.visits();
    w.audit_population("24 towns", &initial);
    assert_eq!(w.npcs.len(), 136);
    let bodies: Vec<_> = w.npcs.all().iter().map(|n| (n.actor.id, n.body)).collect();
    let visits = w.npcs.visits();
    let start = Instant::now();
    let mut neighbors = 0;
    for &(id, body) in &bodies {
        neighbors += w.npcs.obstacles(id, body, &[]).len();
    }
    println!("occupancy_visits={occupancy_visits} obstacle_queries={} visits={} neighbors={neighbors} time={:?}",bodies.len(),w.npcs.visits()-visits,start.elapsed());
    let directory = dir();
    let path = directory.path().join("world.bin");
    let start = Instant::now();
    w.save(&path).unwrap();
    let save = start.elapsed();
    let start = Instant::now();
    let mut loaded = VoxelWorld::load(&path).unwrap();
    let read = start.elapsed();
    assert_eq!(loaded.containers, w.containers);
    assert_eq!(loaded.terrain.columns(), w.terrain.columns());
    assert_eq!(records(&loaded), records(&w));
    let start = Instant::now();
    for &c in cols.iter().rev() {
        loaded.ensure_column(c).unwrap();
    }
    println!(
        "generation={elapsed:?} save={save:?} load={read:?} revisit={:?}",
        start.elapsed()
    );
    assert_eq!(records(&loaded), records(&w));
}

fn records(w: &VoxelWorld) -> Vec<crate::entity_data::EntityData> {
    let mut entities = w.captured_entities().unwrap();
    entities.sort_by_key(|e| e.network_id);
    entities
}

const TOOL: [i32; 3] = [-385, 34, 198];
const EAST: [f32; 3] = [-373.5, 34., 201.5];
const NEXT: [i32; 2] = [-24, 12];

fn guard(w: &VoxelWorld) -> Option<Actor3d> {
    w.npcs
        .all()
        .iter()
        .find(|n| n.actor.id == ID)
        .map(|n| n.actor.clone())
}

#[test]
fn stream_travel_and_reverse_exploration_agree() {
    let mut w = VoxelWorld::new(12345).unwrap();
    let (tx, _rx) = mpsc::channel(128);
    w.register_at(1, tx, [-384.5, 34., 203.5]).unwrap();
    w.warm_region(KEEP);
    w.stream_chunks();
    assert!(w.players[&1].view.sent_columns.contains(&KEEP));
    let original = guard(&w).unwrap();
    assert_eq!(original.position, AT);
    let directory = dir();
    let path = directory.path().join("world.bin");
    w.unregister_player(1);
    w.save(&path).unwrap();
    let mut w = VoxelWorld::load(&path).unwrap();
    w.ensure_column(NEXT).unwrap();
    let mut other = VoxelWorld::new(12345).unwrap();
    other.ensure_column(NEXT).unwrap();
    other.ensure_column(KEEP).unwrap();
    assert_eq!(w.terrain, other.terrain);
    assert_eq!(w.containers, other.containers);
    assert_eq!(records(&w).last(), records(&other).last());
    let mut travel = VoxelWorld::new(12345).unwrap();
    let (tx, _rx) = mpsc::channel(128);
    travel.register_player(1, tx).unwrap();
    travel.chat(1, "/tp -373.5 34 201.5".into()).unwrap();
    travel.finish_travel();
    assert_eq!(travel.players[&1].character.body.position, EAST);
    assert_eq!(guard(&travel), Some(original));
    for world in [&mut travel, &mut other, &mut w] {
        assert!(world.try_column(KEEP).unwrap());
        world.ensure_column(KEEP).unwrap();
        assert_eq!(world.npcs.len(), 4);
        assert_eq!(
            records(world).last().unwrap().uuid,
            super::zombie_uuid(12345, ID)
        );
    }
}

#[test]
fn orphaned_guard_cannot_replace_a_valid_checkpoint() {
    let directory = dir();
    let path = directory.path().join("world.bin");
    let mut w = VoxelWorld::new(12345).unwrap();
    w.ensure_column(KEEP).unwrap();
    w.save(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    w.terrain.unload_column(KEEP);
    w.containers.retain(|&[x, _, z], _| column_of(x, z) != KEEP);
    assert!(w
        .save(&path)
        .unwrap_err()
        .to_string()
        .contains("entity outside generated columns"));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(guard(&loaded).unwrap().position, AT);
    assert!(loaded.containers.contains_key(&TOOL));
}

#[test]
fn conflicting_facts_abort_before_any_publication() {
    let mut clean = VoxelWorld::new(12345).unwrap();
    clean.ensure_column(KEEP).unwrap();
    let stock = &clean.containers[&TOOL];
    for case in ["partial", "container", "tool"] {
        let mut w = VoxelWorld::new(12345).unwrap();
        match case {
            "partial" => assert!(w.terrain.apply_chunk([-400, 112, 192], &[AIR; 4096])),
            "container" => {
                w.containers.insert(TOOL, stock.clone());
            }
            _ => w
                .restored_instances
                .check(CROWBAR, 1, stock.items[0].instance)
                .unwrap(),
        }
        let map = w.terrain.clone();
        let before = w.containers.clone();
        w.warm_region(KEEP);
        assert!(w.try_column(KEEP).is_err());
        assert!(w.ensure_column(KEEP).is_err());
        assert_eq!(w.terrain, map);
        assert_eq!(w.containers, before);
        assert_eq!(w.npcs.len(), 3);
    }
}

#[test]
fn live_occupancy_protection_and_capacity_skip_only_once() {
    for case in [
        "player",
        "actor",
        "device",
        "spawn",
        "bootstrap",
        "full",
        "profile",
    ] {
        let mut w = VoxelWorld::new(12345).unwrap();
        let (tx, _rx) = mpsc::channel(16);
        let mut release = None;
        match case {
            "player" => w.register_at(1, tx, [-384.1, 35., 201.5]).unwrap(),
            "profile" => {
                w.register_profile(1, super::zombie_uuid(12345, ID), "guard".into(), tx)
                    .unwrap();
            }
            "actor" => release = Some(w.spawn_test_npc(4, AT)),
            "device" => {
                w.terrain.equipment.insert(
                    1,
                    crate::assembly::tests::device(1, EquipmentKind::Tank, [-385, 35, 201]),
                );
            }
            "spawn" => w.spawn_sites[0] = [-384.5, 100., 201.5],
            "bootstrap" => w.spawn_sites.clear(),
            "full" => {
                for i in 3..crate::entity_data::MAX_ENTITIES as u32 {
                    release = Some(w.spawn_test_npc(i, w.spawn_sites[0]));
                }
            }
            _ => unreachable!(),
        }
        let before = records(&w);
        w.ensure_column(KEEP).unwrap();
        assert_eq!(records(&w), before, "{case}");
        assert!(w.containers[&TOOL].items[0].instance.is_some());
        if let Some(h) = release {
            w.npcs.despawn(h);
        }
        w.unregister_player(1);
        w.terrain.equipment.clear();
        w.spawn_sites = terrain::spawn_sites(&w.terrain);
        w.ensure_column(KEEP).unwrap();
        assert!(guard(&w).is_none(), "{case}");
        if case == "full" {
            w.ensure_column([-46, -28]).unwrap();
            assert_eq!(w.npcs.len(), 10_000);
            let directory = dir();
            let path = directory.path().join("world.bin");
            w.save(&path).unwrap();
            let mut restored = VoxelWorld::load(&path).unwrap();
            assert_eq!(records(&restored), records(&w));
            restored.ensure_column(KEEP).unwrap();
            assert!(guard(&restored).is_none());
        }
    }
}

#[test]
fn restored_arbitrary_ids_are_reserved_without_replacing_the_owner() {
    let uuid = super::zombie_uuid(12345, ID);
    for case in ["id", "uuid", "profile", "instance"] {
        let mut w = VoxelWorld::new(12345).unwrap();
        let directory = dir();
        let path = directory.path().join("world.bin");
        match case {
            "id" | "uuid" => {
                let mut n = Npc::zombie(ID, uuid, w.spawn_sites[0]);
                if case == "id" {
                    n.uuid = [8; 16];
                } else {
                    n.actor.id = u32::MAX;
                }
                w.npcs.spawn((n,));
            }
            "profile" => {
                let (tx, _rx) = mpsc::channel(16);
                w.register_profile(1, uuid, "offline".into(), tx).unwrap();
                w.unregister_player(1);
            }
            _ => {
                w.ground.items_for_test_mut()[0].item_id = CROWBAR.into();
                w.ground.items_for_test_mut()[0].instance = Some(ItemInstance {
                    uuid,
                    durability: 22,
                });
            }
        }
        let before = records(&w);
        w.save(&path).unwrap();
        let mut w = VoxelWorld::load(&path).unwrap();
        w.ensure_column(KEEP).unwrap();
        assert_eq!(records(&w), before, "{case}");
        assert_eq!(w.containers[&TOOL].items[0].item_id, CROWBAR);
        w.save(&path).unwrap();
        let mut loaded = VoxelWorld::load(&path).unwrap();
        loaded.ensure_column(KEEP).unwrap();
        assert_eq!(records(&loaded), before);
        assert_eq!(loaded.containers, w.containers);
    }
}

fn survivor(w: &mut VoxelWorld) -> mpsc::Receiver<ServerMessage> {
    let (tx, rx) = mpsc::channel(512);
    w.register_profile(1, [1; 16], "Walker".into(), tx).unwrap();
    rx
}

fn step(w: &mut VoxelWorld, rx: &mut mpsc::Receiver<ServerMessage>, input: PlayerInput) {
    let seq = w.players[&1].connection.inputs.last_seq + 1;
    w.input_for_life(1, 1, seq, input).unwrap();
    w.tick();
    while rx.try_recv().is_ok() {}
    assert_eq!(w.players[&1].connection.inputs.last_seq, seq);
    assert!(w.players[&1].character.hp > 0);
}

// Only move a fresh survivor. The first client visit must generate KEEP.
#[test]
#[ignore = "writes a fresh starting checkpoint for Godot zombie_encounter.gd"]
fn keep_graphics_start() {
    let key: u64 = std::env::var("EXA_KEEP_FIXTURE").unwrap().parse().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r4-f2");
    std::fs::create_dir_all(&root).unwrap();
    let dir = root.join(format!("keep-{key}"));
    std::fs::create_dir(&dir).unwrap();
    let mut w = VoxelWorld::new(12345).unwrap();
    w.mode = GameMode::Survival;
    let _rx = survivor(&mut w);
    let start = [-370.5, 34., 201.5];
    w.ensure_column(NEXT).unwrap();
    assert!(!overlaps_grid(start, &w.terrain));
    assert!(w.terrain.solid([-371, 33, 201]));
    assert!(!w.terrain.has_column(KEEP));
    w.players.get_mut(&1).unwrap().character.body.position = start;
    w.save(&dir.join("world3d.bin")).unwrap();
    std::fs::write(
        dir.join("client.uuid"),
        uuid::Uuid::from_bytes([1; 16]).to_string(),
    )
    .unwrap();
}

#[test]
fn survival_keep_swing_crossing_sleep_reopen_kill_and_loot() {
    let directory = dir();
    let path = directory.path().join("world.bin");
    let mut w = VoxelWorld::new(12345).unwrap();
    w.mode = GameMode::Survival;
    let mut rx = survivor(&mut w);
    // Start on the east approach, exactly 14 m from the west wall guard.
    let start = [-370.5, 34., 201.5];
    w.ensure_column(NEXT).unwrap();
    assert!(!overlaps_grid(start, &w.terrain));
    assert!(w.terrain.solid([-371, 33, 201]));
    w.players.get_mut(&1).unwrap().character.body.position = start;
    w.warm_region(KEEP);
    for _ in 0..20 {
        step(&mut w, &mut rx, Default::default());
    }
    assert!(distance(guard(&w).unwrap().position, AT) < 0.01);
    assert!(clear_line_grid(
        [-370.5, 35., 201.5],
        [-384.5, 35., 201.5],
        &w.terrain
    ));
    step(
        &mut w,
        &mut rx,
        PlayerInput {
            attack: true,
            ..Default::default()
        },
    );
    for _ in 0..16 {
        step(&mut w, &mut rx, Default::default());
    }
    let investigating = guard(&w).unwrap();
    println!(
        "swing from {:?} investigation={investigating:?}",
        w.players[&1].character.body.position
    );
    assert!(
        distance(start, investigating.position) > 13. && column_at(investigating.position) == NEXT
    );
    // Close the distance on foot, then stop in the doorway.
    for _ in 0..35 {
        step(
            &mut w,
            &mut rx,
            PlayerInput {
                forward: 1.,
                yaw: -std::f32::consts::FRAC_PI_2,
                ..Default::default()
            },
        );
    }
    let seen = guard(&w).unwrap();
    assert!(seen.position[0] > investigating.position[0] + 1.);
    assert!(distance(w.players[&1].character.body.position, seen.position) < 13.);
    let door = w.players[&1].character.body.position;
    println!("chase at {door:?} guard={seen:?}");
    w.chat(1, "/spawn".into()).unwrap();
    assert!(distance(w.players[&1].character.body.position, seen.position) > 48.);
    for _ in 0..60 {
        step(&mut w, &mut rx, Default::default());
    }
    assert_eq!(guard(&w), Some(seen.clone()));
    w.unregister_player(1);
    w.save(&path).unwrap();
    let mut w = VoxelWorld::load(&path).unwrap();
    assert_eq!(guard(&w), Some(seen));
    let mut rx = survivor(&mut w);
    w.players.get_mut(&1).unwrap().character.body.position = door;
    for _ in 0..320 {
        let Some(enemy) = guard(&w) else { break };
        let d = distance(w.players[&1].character.body.position, enemy.position);
        step(
            &mut w,
            &mut rx,
            PlayerInput {
                attack: d < 2.45,
                yaw: -std::f32::consts::FRAC_PI_2,
                pitch: -0.35,
                ..Default::default()
            },
        );
    }
    assert!(guard(&w).is_none());
    assert_eq!(
        w.players[&1].character.inventory.slots[0]
            .as_ref()
            .unwrap()
            .instance
            .unwrap()
            .durability,
        57
    );
    println!("kill tick={} hp={}", w.tick, w.players[&1].character.hp);
    w.save(&path).unwrap();
    let mut w = VoxelWorld::load(&path).unwrap();
    let mut rx = survivor(&mut w);
    for c in [KEEP, NEXT] {
        w.ensure_column(c).unwrap();
    }
    assert_eq!(w.npcs.len(), 3);
    for [x, z] in [[-383.5, 201.5], [-383.5, 198.5]] {
        for _ in 0..120 {
            let [a, _, b] = w.players[&1].character.body.position;
            if (x - a).hypot(z - b) < 0.1 {
                break;
            }
            step(
                &mut w,
                &mut rx,
                PlayerInput {
                    forward: 1.,
                    yaw: (x - a).atan2(b - z),
                    ..Default::default()
                },
            );
        }
        assert!(distance(w.players[&1].character.body.position, [x, 34., z]) < 0.12);
    }
    let loot = w.containers[&TOOL].items[0].clone();
    assert_eq!(
        exa_simulation::targeted_container(
            &w.terrain,
            w.players[&1].character.body.position,
            -std::f32::consts::FRAC_PI_2,
            -0.92
        ),
        Some(TOOL)
    );
    w.container_command(1, ContainerCommand::Open { position: TOOL });
    assert_eq!(w.players[&1].actions.open_container, Some(TOOL));
    w.container_command(
        1,
        ContainerCommand::Transfer {
            position: TOOL,
            revision: 0,
            inventory_revision: w.players[&1].character.inventory.revision,
            slot: 0,
            target: None,
            quantity: 1,
            deposit: false,
        },
    );
    assert!(w.players[&1]
        .character
        .inventory
        .slots
        .iter()
        .flatten()
        .any(|i| *i == loot));
    assert!(w.containers[&TOOL].items.is_empty());
    w.save(&path).unwrap();
    let w = VoxelWorld::load(&path).unwrap();
    assert!(w.containers[&TOOL].items.is_empty());
    assert_eq!(w.npcs.len(), 3);
}
