use super::*;
use crate::frontier_data::{Energy, Transfer};
use exa_model::{
    relief::{Character, Phase, DELIVERY_TICKS},
    vehicle::VehicleSlot,
};
use exa_simulation::vehicle::VehiclePose;
use survivors::{
    roster::{Action, External},
    FirstExploration, Identity,
};

mod checkpoint;

const A: [u8; 16] = [7; 16];
const B: [u8; 16] = [8; 16];

fn world() -> VoxelWorld {
    let mut w = VoxelWorld::fixture(12345);
    w.npcs.clear();
    w.mode = GameMode::Survival;
    w
}

fn login(w: &mut VoxelWorld, id: u32, uuid: [u8; 16]) -> mpsc::Receiver<ServerMessage> {
    let (tx, rx) = mpsc::channel(512);
    w.register_profile(id, uuid, format!("user-{id}"), tx)
        .unwrap();
    rx
}

// Stage a complete unseen room with a real generated anchor. Keep it away
// from the spawn and streaming radius, with no other actors or equipment.
fn resident(w: &mut VoxelWorld, x: i32, kind: FurnitureKind) -> Identity {
    let mut staged = Grid::unknown();
    let column = [x, -10];
    let [x, z] = column.map(|n| n * CHUNK_EDGE);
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
    staged.set(position, kind.block(FurnitureFacing::PosZ));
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
    let key = plan.candidates()[0].identity();
    w.frontier
        .roster
        .as_mut()
        .unwrap()
        .create(
            &plan,
            key,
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
    key
}

fn accept(w: &mut VoxelWorld, key: Identity) {
    let actor = Character::new(A, 1).unwrap();
    let roster = w.frontier.roster.as_mut().unwrap();
    let panel = roster.panel(w.clock, key.network_id, actor).unwrap();
    let candidate = roster
        .prepare(w.clock, actor, panel, Action::Accept(1))
        .unwrap();
    roster.commit(w.clock, actor, candidate).unwrap();
}

#[test]
fn first_login_rejects_conflicting_keys_without_replacing_or_registering_players() {
    let mut w = world();
    let _a = login(&mut w, 1, A);
    let first = w.players[&1].character.inventory.clone();
    let tool = first.slots[0].as_ref().unwrap().instance.unwrap().uuid;
    let key = resident(&mut w, -2, FurnitureKind::MedicalCabinet);
    let before = w.frontier_snapshot().unwrap();
    assert_eq!(before.roster.scores.len(), 1);
    let (tx, _rx) = mpsc::channel(32);
    for (id, uuid) in [
        (0, B),
        (1, B),
        (2, A),
        (2, tool),
        (2, [0; 16]),
        (key.network_id, B),
        (2, key.uuid),
    ] {
        assert!(w
            .register_profile(id, uuid, "conflict".into(), tx.clone())
            .is_err());
        assert_eq!(w.player_count(), 1);
        assert_eq!(w.players[&1].character.inventory, first);
        assert_eq!(w.frontier_snapshot().unwrap(), before);
    }
    assert!(w.register_player(1, tx.clone()).is_err());
    let sites = std::mem::take(&mut w.spawn_sites);
    assert!(w.register_profile(2, B, "blocked".into(), tx).is_err());
    w.spawn_sites = sites;
    assert_eq!(w.frontier_snapshot().unwrap(), before);
    let _b = login(&mut w, 2, B);
    w.unregister_player(1);
    w.survival.lives.get_mut(&A).unwrap().generation = 2;
    let (tx, _rx) = mpsc::channel(32);
    assert!(w.register_profile(3, A, "stale".into(), tx).is_err());
    assert_eq!(w.player_count(), 1);
    w.survival.lives.get_mut(&A).unwrap().generation = 1;
    let _again = login(&mut w, 3, A);
    assert_eq!(w.players[&3].character.inventory, first);
    assert_eq!(w.frontier_snapshot().unwrap().roster.scores.len(), 2);
}

#[test]
fn rejected_retirement_and_succession_do_not_move_items_or_publish_lives() {
    let mut w = world();
    let _a = login(&mut w, 1, A);
    let key = resident(&mut w, -1, FurnitureKind::Toolbox);
    accept(&mut w, key);
    let before = w.frontier_snapshot().unwrap();
    let p = w.players.get_mut(&1).unwrap();
    let bag = p.character.inventory.clone();
    p.hurt(injury::Damage::OutOfWorld);
    p.character.life.generation = 2;
    w.end_life(1);
    assert_eq!(w.players[&1].character.inventory, bag);
    assert!(!w.awaiting_successor(1));
    assert!(!w.take_survival_dirty());
    w.players.get_mut(&1).unwrap().character.life.generation = 1;
    assert_eq!(w.frontier_snapshot().unwrap(), before);
    w.end_life(1);
    assert!(w.take_survival_dirty());
    let dead = w.frontier_snapshot().unwrap();
    // Force a mismatch past the outer generation gate. Roster must reject
    // skipping a generation inside the starter allocator's commit.
    w.players.get_mut(&1).unwrap().character.life.generation = 2;
    w.new_character(1, 2);
    assert!(w.awaiting_successor(1));
    assert!(w.players[&1].character.inventory.is_empty());
    assert!(!w.take_survival_dirty());
    w.players.get_mut(&1).unwrap().character.life.generation = 1;
    assert_eq!(w.frontier_snapshot().unwrap(), dead);
}

#[test]
fn offline_deadline_pause_death_and_successor_settle_each_claim_once() {
    let mut w = world();
    // A migrated world's simulation tick can be ahead of its calendar.
    w.tick = 50_000;
    let _a = login(&mut w, 1, A);
    let early = resident(&mut w, -3, FurnitureKind::MedicalCabinet);
    let late = resident(&mut w, -2, FurnitureKind::MedicalCabinet);
    let road = resident(&mut w, -1, FurnitureKind::Toolbox);
    accept(&mut w, early);
    for _ in 0..3 {
        w.tick();
    }
    accept(&mut w, late);
    accept(&mut w, road);
    let owner = Character::new(A, 1).unwrap();
    w.unregister_player(1);
    let frozen = w.frontier_snapshot().unwrap();
    for _ in 0..5 {
        w.tick();
    }
    assert_eq!(w.frontier_snapshot().unwrap(), frozen);
    assert_eq!(w.tick, 50_003);
    let _b = login(&mut w, 2, B);
    // Skip unrelated movement and streaming. Exercise the real tick on
    // both sides of the deadline, including the exact due step.
    while w.clock.elapsed_ticks() < DELIVERY_TICKS - 2 {
        w.clock.advance_tick();
        w.tick += 1;
    }
    w.tick();
    assert_eq!(
        w.frontier.roster.as_ref().unwrap().pending(owner).count(),
        3
    );
    w.tick();
    let due = w.frontier_snapshot().unwrap();
    assert_eq!(due.roster.as_of, DELIVERY_TICKS);
    assert_eq!(due.roster.scores[0].valley_aid, -1);
    assert_eq!(
        w.frontier.roster.as_ref().unwrap().pending(owner).count(),
        2
    );
    let _again = login(&mut w, 3, A);
    assert_eq!(w.frontier_snapshot().unwrap(), due);
    w.players
        .get_mut(&3)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.tick();
    assert!(w.awaiting_successor(3));
    assert!(w.players[&3].character.inventory.is_empty());
    let dead = w.frontier_snapshot().unwrap();
    let score = dead.roster.scores[0];
    assert_eq!(
        (
            score.uuid,
            score.generation,
            score.valley_aid,
            score.road_crew
        ),
        (A, 1, -2, -1)
    );
    assert_eq!(dead.roster.scores[1].valley_aid, 0);
    assert_eq!(
        w.frontier.roster.as_ref().unwrap().pending(owner).count(),
        0
    );
    assert!(dead.roster.residents.iter().all(
        |r| matches!(r.phase, Phase::Waiting { .. }) && r.stock.bandages + r.stock.scrap == 11
    ));
    w.end_life(3);
    w.new_character(3, 2);
    w.unregister_player(3);
    let _dead = login(&mut w, 4, A);
    assert_eq!(w.frontier_snapshot().unwrap(), dead);
    let stale = w.captured_survival().unwrap();
    w.new_character(4, 1);
    assert!(w.captured_frontier(Some(&stale)).is_err());
    let next = w.frontier_snapshot().unwrap();
    let score = next.roster.scores[0];
    assert_eq!(
        (score.generation, score.valley_aid, score.road_crew),
        (2, 0, 0)
    );
    assert_eq!(next.roster.residents, dead.roster.residents);
    let bag = w.players[&4].character.inventory.clone();
    w.new_character(4, 1);
    assert_eq!(w.players[&4].character.inventory, bag);
    assert_eq!(w.frontier_snapshot().unwrap(), next);
    assert!(w
        .frontier
        .roster
        .as_ref()
        .unwrap()
        .standing(owner)
        .is_none());
}

#[test]
fn v28_reopen_seeds_complete_lives_without_backfill_or_disk_changes() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c1c2a-validation/worlds");
    std::fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = dir.path().join("world3d.bin");
    let mut w = VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap();
    assert_eq!(w.world_seed, 12345);
    assert!(w.frontier_snapshot().unwrap().roster.scores.is_empty());
    let _a = login(&mut w, 1, A);
    let _b = login(&mut w, 2, B);
    w.tick();
    for id in [1, 2] {
        w.players
            .get_mut(&id)
            .unwrap()
            .hurt(injury::Damage::OutOfWorld);
        w.end_life(id);
    }
    w.new_character(1, 1);
    w.unregister_player(1);
    let expected = w.frontier_snapshot().unwrap();
    assert_eq!(expected.roster.scores[0].generation, 2);
    let columns = w.terrain.columns();
    assert!(!path.exists());
    w.save(&path).unwrap();
    drop(w);
    regions::legacy_manifest(&path, 28);
    let bytes = std::fs::read(&path).unwrap();
    let mut save: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
    assert_eq!(save.version, 28);
    let mut loaded = VoxelWorld::open_or_create(&path, GameMode::Sandbox).unwrap();
    assert_eq!(loaded.mode(), GameMode::Survival);
    assert_eq!(loaded.terrain.columns(), columns);
    assert_eq!(loaded.frontier_snapshot().unwrap(), expected);
    assert!(expected.roster.residents.is_empty());
    assert!(expected
        .roster
        .scores
        .iter()
        .all(|s| (s.valley_aid, s.road_crew) == (0, 0)));
    let _dead = login(&mut loaded, 3, B);
    assert!(loaded.awaiting_successor(3));
    let _alive = login(&mut loaded, 4, A);
    assert_eq!(loaded.players[&4].character.life.generation, 2);
    assert_eq!(loaded.frontier_snapshot().unwrap(), expected);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    drop(loaded);
    // A duplicate key with the same value would pass a count check after
    // ordinary BTreeMap deserialization.
    let lives = &save.survival.as_ref().unwrap().lives;
    let map = rmp_serde::to_vec(lives).unwrap();
    assert_eq!(map[0], 0x82);
    let offset = bytes
        .windows(map.len())
        .position(|v| v == map.as_slice())
        .unwrap();
    let mut duplicate = bytes[..offset].to_vec();
    duplicate.push(0x83);
    duplicate.extend_from_slice(&map[1..]);
    duplicate.extend(rmp_serde::to_vec(&A).unwrap());
    duplicate.extend(rmp_serde::to_vec(&lives[&A]).unwrap());
    duplicate.extend_from_slice(&bytes[offset + map.len()..]);
    std::fs::write(&path, &duplicate).unwrap();
    let Err(error) = VoxelWorld::load(&path) else {
        panic!("duplicate life accepted");
    };
    assert!(format!("{error:#}").contains("duplicate profile UUID"));
    assert_eq!(std::fs::read(&path).unwrap(), duplicate);
    save.survival.as_mut().unwrap().lives.remove(&B);
    let mut bad = bytes[..8].to_vec();
    bad.extend(rmp_serde::to_vec(&save).unwrap());
    std::fs::write(&path, &bad).unwrap();
    assert!(VoxelWorld::load(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), bad);
}

#[test]
fn sandbox_fleet_and_energy_capture_together_without_any_community() {
    let mut w = VoxelWorld::fixture(41);
    let _a = login(&mut w, 1, A);
    w.tick();
    assert!(w.frontier.roster.is_none());
    let empty = w.frontier_snapshot().unwrap();
    assert_eq!(empty.roster.seed, 41);
    assert_eq!(empty.roster.as_of, 1);
    assert!(empty.roster.residents.is_empty() && empty.roster.scores.is_empty());
    assert_eq!(empty.energy, Energy::default());
    let pose = VehiclePose::new([37., 7., 30.], 0.).unwrap();
    let fleet = &mut w.frontier.fleet;
    let id = fleet.create(pose, &w.terrain, &[]).unwrap();
    let car = fleet.get(id).unwrap();
    let mut assembly = car.assembly;
    let engine = VehicleSlot::Engine;
    assembly
        .install(car.service_context(), engine, engine.part())
        .unwrap();
    let fuel = assembly
        .load_one(car.service_context(), "exa:plank")
        .unwrap();
    fleet
        .replace(
            id,
            car.revision,
            fleet::Change::Service(assembly),
            &w.terrain,
            &[],
        )
        .unwrap();
    assert!(w.frontier_snapshot().is_err());
    w.frontier.energy = empty
        .energy
        .preview(Transfer::Load("exa:plank"), 0, fuel)
        .unwrap();
    let full = w.frontier_snapshot().unwrap();
    assert_eq!(full.fleet.vehicles[0].assembly.fuel_millijoules, fuel);
    assert_eq!(full.energy.loaded_mj(), u128::from(fuel));
    assert_eq!(full.fleet.next_id, 2);
    assert!(empty.fleet.vehicles.is_empty());
}

#[test]
fn guests_have_no_profile_and_inconsistent_clock_or_seed_cannot_be_captured() {
    let mut w = world();
    let (tx, _rx) = mpsc::channel(32);
    w.register_player(1, tx).unwrap();
    w.tick();
    assert!(w.frontier_snapshot().unwrap().roster.scores.is_empty());
    w.unregister_player(1);
    assert!(w.saved_players.is_empty());
    let _a = login(&mut w, 2, A);
    w.world_seed += 1;
    assert!(w.frontier_snapshot().is_err());
    w.world_seed -= 1;
    w.tick += 1;
    w.clock.advance_tick();
    assert!(w.frontier_snapshot().is_err());
    w.tick();
    assert_eq!(w.frontier_snapshot().unwrap().roster.as_of, 3);
    let before = (w.tick, w.clock);
    let mut future = w.clock;
    future.advance_tick();
    future.advance_tick();
    w.frontier.roster.as_mut().unwrap().advance(future).unwrap();
    w.tick();
    assert_eq!((w.tick, w.clock), before);
}

fn offline(dead: bool) -> VoxelWorld {
    let mut w = world();
    let _rx = login(&mut w, 1, A);
    if dead {
        w.players
            .get_mut(&1)
            .unwrap()
            .hurt(injury::Damage::OutOfWorld);
        w.end_life(1);
    }
    w.unregister_player(1);
    w
}

fn mismatched_reconnect(dead: bool) {
    // Each side is independently valid and carries the same seed, clock,
    // UUID and generation. Only the derived retirement flag differs.
    let mut w = offline(dead);
    let mut other = offline(!dead);
    let before = w.frontier_snapshot().unwrap();
    let peer = other.frontier_snapshot().unwrap();
    assert_eq!(before, peer);
    std::mem::swap(&mut w.frontier.roster, &mut other.frontier.roster);
    let (tx, _rx) = mpsc::channel(32);
    assert!(w.register_profile(2, A, "mismatch".into(), tx).is_err());
    assert_eq!(w.player_count(), 0);
    assert_eq!(w.survival.lives[&A].died_at.is_some(), dead);
    std::mem::swap(&mut w.frontier.roster, &mut other.frontier.roster);
    assert_eq!(w.frontier_snapshot().unwrap(), before);
    assert_eq!(other.frontier_snapshot().unwrap(), peer);
    let _again = login(&mut w, 3, A);
    assert_eq!(w.awaiting_successor(3), dead);
    w.new_character(3, 1);
    assert_eq!(
        w.players[&3].character.life.generation,
        if dead { 2 } else { 1 }
    );
    assert!(w.frontier_snapshot().is_ok());
}

#[test]
fn living_profile_cannot_reconnect_to_retired_roster() {
    mismatched_reconnect(false);
}

#[test]
fn dead_profile_cannot_reconnect_to_living_roster() {
    mismatched_reconnect(true);
}

#[test]
fn last_persistable_step_freezes_both_clocks_and_the_next_deadline() {
    let mut w = world();
    let _a = login(&mut w, 1, A);
    let key = resident(&mut w, -3, FurnitureKind::MedicalCabinet);
    accept(&mut w, key);
    // Old worlds can have a calendar much younger than the simulation.
    for _ in 0..DELIVERY_TICKS - 2 {
        w.advance_calendar().unwrap();
    }
    w.tick = i64::MAX as u64 - 1;
    w.tick();
    let last = (i64::MAX as u64, DELIVERY_TICKS - 1);
    assert_eq!((w.tick, w.clock.elapsed_ticks()), last);
    let before = w.frontier_snapshot().unwrap();
    let owner = Character::new(A, 1).unwrap();
    assert_eq!(
        w.frontier.roster.as_ref().unwrap().pending(owner).count(),
        1
    );
    for _ in 0..2 {
        w.tick();
        assert_eq!((w.tick, w.clock.elapsed_ticks()), last);
        assert_eq!(w.frontier_snapshot().unwrap(), before);
        assert_eq!(
            w.frontier.roster.as_ref().unwrap().pending(owner).count(),
            1
        );
    }
}
