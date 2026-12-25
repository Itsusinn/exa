//! Synthetic vehicle placement, parts and seating, no driving command or
//! driving tick. Use the same Fleet and solver calls as the disconnect tests.
use super::*;
use crate::frontier_data::Transfer;
use exa_model::vehicle::{VehicleSlot, CARGO_SLOTS};
use exa_simulation::vehicle::{drive, Blocked, VehiclePose};
use fleet::{Change, VehicleId};
use std::fs;

mod claims;
mod rejection;

const A: [u8; 16] = [7; 16];
const B: [u8; 16] = [8; 16];
const TOOL: [u8; 16] = [56; 16];
const PARK: [f32; 3] = [40.5, 7., 30.5];

pub(super) fn login(w: &mut VoxelWorld, id: u32, uuid: [u8; 16]) -> mpsc::Receiver<ServerMessage> {
    let (tx, rx) = mpsc::channel(512);
    w.register_profile(id, uuid, format!("driver-{}", uuid[0]), tx)
        .unwrap();
    rx
}

pub(super) fn world() -> VoxelWorld {
    let mut w = VoxelWorld::fixture(12345);
    w.npcs.clear();
    w.mode = GameMode::Survival;
    w
}

fn knife() -> InventoryEntry {
    InventoryEntry {
        item_id: "exa:craft/stone_knife".into(),
        instance: Some(ItemInstance {
            uuid: TOOL,
            durability: 17,
        }),
        quantity: 1,
    }
}

fn change(w: &mut VoxelWorld, id: VehicleId, change: Change) {
    let revision = w.frontier.fleet.get(id).unwrap().revision;
    w.frontier
        .fleet
        .replace(id, revision, change, &w.terrain, &[])
        .unwrap();
}

pub(super) fn car(w: &mut VoxelWorld, position: [f32; 3], yaw: f32) -> VehicleId {
    let pose = VehiclePose::new(position, yaw).unwrap();
    let id = w.frontier.fleet.create(pose, &w.terrain, &[]).unwrap();
    let row = w.frontier.fleet.get(id).unwrap();
    let mut assembly = row.assembly;
    for slot in VehicleSlot::ALL {
        assembly
            .install(row.service_context(), slot, slot.part())
            .unwrap();
    }
    assert!(assembly.impact(VehicleSlot::RearAxle, 3100).unwrap() > 0);
    let fuel = assembly
        .load_one(row.service_context(), "exa:plank")
        .unwrap();
    let credit = w
        .frontier
        .energy
        .preview(Transfer::Load("exa:plank"), 0, fuel)
        .unwrap();
    change(w, id, Change::Service(assembly));
    w.frontier.energy = credit;
    id
}

pub(super) fn board(w: &mut VoxelWorld, id: VehicleId, driver: u32) {
    change(w, id, Change::Board(driver));
    let pose = w.frontier.fleet.driven_by(driver).unwrap().state.pose;
    w.players.get_mut(&driver).unwrap().character.body.position = pose.driver_feet();
}

fn exit(w: &VoxelWorld, id: u32) -> Result<[f32; 3], Blocked> {
    let row = w.frontier.fleet.driven_by(id).unwrap();
    let pose = row.state.pose;
    w.vehicle_neighbors(pose.position(), id, Some(row.id))
        .unwrap()
        .view(&w.terrain)
        .exit(pose)
}

fn scratch() -> tempfile::TempDir {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c3b2b-validation/worlds");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn gas() -> PlayerInput {
    PlayerInput {
        forward: 1.,
        sprint: true,
        ..Default::default()
    }
}

// One real queued input and solver result per step. Carry the accepted
// receipt (which may force parking at the revision boundary) into the body.
fn advance(w: &mut VoxelWorld, driver: u32, seq: u32) -> drive::DriveStep {
    w.input(driver, seq, gas()).unwrap();
    let input = w
        .players
        .get_mut(&driver)
        .unwrap()
        .connection
        .inputs
        .execute(PlayerInput::default(), |_| {});
    let car = w.frontier.fleet.driven_by(driver).unwrap();
    let local = w
        .vehicle_neighbors(car.state.pose.position(), driver, Some(car.id))
        .unwrap();
    let step = drive::step(&local.view(&w.terrain), car.state, car.assembly, input).unwrap();
    let mut energy = w.frontier.energy;
    if step.spent_millijoules > 0 {
        energy = energy
            .preview(
                Transfer::Drive(step.spent_millijoules),
                car.assembly.fuel_millijoules(),
                step.assembly.fuel_millijoules(),
            )
            .unwrap();
    }
    let receipt = w
        .frontier
        .fleet
        .replace(
            car.id,
            car.revision,
            Change::Drive { driver, step },
            &w.terrain,
            &local.actors,
        )
        .unwrap();
    w.frontier.energy = energy;
    let body = &mut w.players.get_mut(&driver).unwrap().character.body;
    body.position = receipt.state.pose.driver_feet();
    body.velocity = receipt
        .state
        .pose
        .forward()
        .map(|v| v * receipt.state.speed_mm_s() as f32 / 1000.);
    body.grounded = false;
    w.advance_calendar().unwrap();
    step
}

fn save_reopen(w: &VoxelWorld, path: &Path) -> VoxelWorld {
    let expected = w.frontier_snapshot().unwrap();
    w.save(path).unwrap();
    assert!(fs::read(path)
        .unwrap()
        .starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let reopened = VoxelWorld::load(path).unwrap();
    assert_eq!(reopened.frontier_snapshot().unwrap(), expected);
    assert_eq!((reopened.tick, reopened.clock), (w.tick, w.clock));
    reopened
}

fn stone() -> InventoryEntry {
    InventoryEntry {
        item_id: "exa:stone".into(),
        quantity: 64,
        instance: None,
    }
}

pub(super) fn lethal(w: &mut VoxelWorld) {
    let p = w.players.get_mut(&1).unwrap();
    p.character.hp = 4;
    p.hurt(injury::Damage::Enemy(GameMode::Survival));
    assert_eq!(p.life_phase(), LifePhase::Fatal);
    assert_eq!(p.character.death_cause, Some(DeathCause::Combat));
}

fn pickup(w: &mut VoxelWorld, id: u32) {
    w.action(
        id,
        PlayerInput {
            pickup: true,
            ..Default::default()
        },
    );
}

#[test]
fn moving_driver_death_releases_both_bindings_once() {
    let mut w = world();
    let _rx = login(&mut w, 1, A);
    let id = car(&mut w, PARK, 0.);
    board(&mut w, id, 1);
    for seq in 1..=43 {
        assert_eq!(advance(&mut w, 1, seq).stop, None);
    }
    let row = w.frontier.fleet.driven_by(1).unwrap();
    assert!(row.state.speed_mm_s() > 0);
    assert_eq!(w.frontier.energy.driven_mj(), 189_000);
    let parked = drive::DriveState::parked(row.state.pose);
    let mut expected = w.frontier_snapshot().unwrap();
    expected.fleet.vehicles[0].revision += 1;
    w.input(1, 44, gas()).unwrap();
    lethal(&mut w);
    assert!(!w.take_survival_dirty());
    w.end_life(1);
    assert!(w.awaiting_successor(1));
    assert!(
        w.frontier.fleet.driven_by(1).is_none(),
        "dead driver still indexed"
    );
    assert_eq!(w.frontier.fleet.get(id).unwrap().driver, None);
    assert_eq!(w.frontier.fleet.get(id).unwrap().state, parked);
    assert_eq!(w.frontier_snapshot().unwrap(), expected);
    assert!(w.take_survival_dirty());
    w.end_life(1);
    assert!(!w.take_survival_dirty());
    assert!(w.input(1, 44, gas()).is_err());
    w.input(1, 45, gas()).unwrap();
    let stream = &w.players[&1].connection.inputs;
    assert_eq!((stream.last_seq, stream.received), (43, 45));
    assert!(stream.inbox.is_empty());
    assert_eq!(w.survival.last_id, 1);
    w.new_character(1, 1);
    w.input_for_life(1, 1, 46, gas()).unwrap();
    assert!(w.players[&1].connection.inputs.inbox.is_empty());
    w.input_for_life(1, 2, 47, gas()).unwrap();
    assert_eq!(w.players[&1].connection.inputs.inbox, [(47, gas())]);
    board(&mut w, id, 1);
    let revision = w.frontier.fleet.get(id).unwrap().revision;
    w.unregister_player(1);
    w.unregister_player(1);
    assert_eq!(w.frontier.fleet.get(id).unwrap().revision, revision + 1);
    assert_eq!(w.survival.last_id, 1);
}

#[test]
fn v29_full_cargo_full_pack_reopens_twice_and_transfers_only_personal_items() {
    let dir = scratch();
    let path = dir.path().join("world.bin");
    let mut w = world();
    let mut rx = login(&mut w, 1, A);
    let id = car(&mut w, PARK, 0.);
    for slot in 0..CARGO_SLOTS {
        change(
            &mut w,
            id,
            Change::Deposit {
                slot,
                item: if slot == 8 { knife() } else { stone() },
            },
        );
    }
    board(&mut w, id, 1);
    assert!(advance(&mut w, 1, 1).state.speed_mm_s() > 0);
    let p = w.players.get_mut(&1).unwrap();
    p.character.inventory.slots[1..].fill(Some(stone()));
    p.character.inventory.selected = 8;
    let stacks: Vec<_> = p.character.inventory.iter().cloned().collect();
    let personal = stacks[0].instance.unwrap().uuid;
    assert_ne!(personal, TOOL);
    assert_eq!(stacks.len(), INVENTORY_SLOTS);
    let seat = p.character.body.position;
    let door = exit(&w, 1).unwrap();
    assert_ne!(seat, door);
    let mut expected = w.frontier_snapshot().unwrap();
    expected.fleet.vehicles[0].revision += 1;
    lethal(&mut w);
    let injuries = w.players[&1].character.injuries;
    w.tick();
    let p = &w.players[&1];
    assert_eq!(p.character.life.died_at, Some(w.clock));
    // Use the actual death tick's actor slice, before any further world change.
    let mut snapshot = None;
    while let Ok(message) = rx.try_recv() {
        if let ServerMessage::World3d(world_frame) = message {
            assert!(world_frame.frontier.private.is_none());
            assert_eq!(
                world_frame.frontier.scene,
                w.public_scene(1, &world_frame.snapshot.actors).unwrap()
            );
            let frame = world_frame.snapshot;
            assert!(snapshot.replace(frame).is_none());
        }
    }
    let frame = snapshot.unwrap();
    assert_eq!(frame.survival.as_ref().unwrap().life, p.character.life);
    assert!(frame.actors.iter().all(|a| a.id != 1));
    let scene = w.public_scene(1, &frame.actors).unwrap();
    let parked = scene.vehicle(id.get()).unwrap();
    let original = &expected.fleet.vehicles[0];
    assert_eq!(parked.target.revision, original.revision);
    assert_eq!(parked.anchor, original.position);
    assert_eq!(parked.yaw, original.yaw);
    assert_eq!(parked.speed_mm_s, 0);
    assert_eq!(parked.driver, None);
    assert_eq!(parked.fuel_millijoules, original.assembly.fuel_millijoules);
    let life = p.character.life;
    assert_eq!(p.character.inventory, PlayerInventory::default());
    assert_eq!(p.character.body.position, seat);
    assert_eq!(p.character.body.velocity, [0.; 3]);
    assert_eq!(w.survival.nearby(door).next().unwrap().position, door);
    assert_eq!(w.survival.nearby(door).next().unwrap().stacks, stacks);
    // Streaming can add residents during this real world tick.
    let committed = w.frontier_snapshot().unwrap();
    assert_eq!(committed.fleet, expected.fleet);
    assert_eq!(committed.energy, expected.energy);
    assert_eq!(committed.roster.scores, expected.roster.scores);
    let expected = committed;
    let mut once = save_reopen(&w, &path);
    let _dead = login(&mut once, 3, A);
    let p = &once.players[&3];
    assert_eq!(p.character.life, life);
    assert_eq!(p.character.injuries, injuries);
    assert_eq!(p.character.death_cause, Some(DeathCause::Combat));
    assert_eq!(p.character.body.position, seat);
    assert!(p.character.inventory.is_empty());
    assert!(!once.collect_remains(3));
    once.end_life(3);
    once.unregister_player(3);
    once.unregister_player(3);
    assert_eq!(once.frontier_snapshot().unwrap(), expected);
    let mut twice = save_reopen(&once, &path);
    assert!(twice.restored_instances.contains(&personal));
    assert_eq!(twice.frontier.fleet.tool_owner(&TOOL), Some(id));
    let _peer = login(&mut twice, 4, B);
    let p = twice.players.get_mut(&4).unwrap();
    p.character.body.position = door;
    p.character.inventory = PlayerInventory::default();
    pickup(&mut twice, 4);
    assert!(twice.survival.columns.is_empty());
    assert_eq!(
        twice.players[&4]
            .character
            .inventory
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        stacks
    );
    assert!(!twice.collect_remains(4));
    assert_eq!(twice.frontier.fleet.snapshot(), expected.fleet);
    assert_eq!(twice.survival.last_id, 1);
    let after = save_reopen(&twice, &path);
    assert!(after.restored_instances.contains(&personal));
}

#[test]
fn closed_sender_empty_inventory_and_last_revision_need_no_drop_or_spawn() {
    let mut w = world();
    drop(login(&mut w, 1, A));
    assert!(w.players[&1].connection.tx.is_closed());
    let id = car(&mut w, PARK, 0.);
    let mut snapshot = w.frontier.fleet.snapshot();
    snapshot.vehicles[0].revision = fleet::MAX_REVISION - 2;
    w.frontier.fleet = fleet::Fleet::restore(snapshot, &w.terrain, |_| false).unwrap();
    board(&mut w, id, 1);
    w.players
        .get_mut(&1)
        .unwrap()
        .character
        .inventory
        .slots
        .fill(None);
    w.spawn_sites.clear();
    w.survival.last_id = i64::MAX as u64 - 1;
    lethal(&mut w);
    w.end_life(1);
    assert!(w.awaiting_successor(1));
    assert!(w.frontier.fleet.driven_by(1).is_none());
    assert!(w.survival.columns.is_empty());
    assert_eq!(w.survival.last_id, i64::MAX as u64 - 1);
    w.unregister_player(1);
    assert_eq!(
        w.frontier.fleet.get(id).unwrap().revision,
        fleet::MAX_REVISION
    );
    assert_eq!(w.saved_players[&A].health, 0.);
}

#[test]
fn broken_axle_does_not_block_death_or_change_the_second_driver() {
    let mut w = world();
    let _a = login(&mut w, 1, A);
    let _b = login(&mut w, 2, B);
    let id = car(&mut w, PARK, 0.);
    let mut assembly = w.frontier.fleet.get(id).unwrap().assembly;
    assembly.impact(VehicleSlot::FrontAxle, 11_900).unwrap();
    change(&mut w, id, Change::Service(assembly));
    let other = car(&mut w, [33.5, 7., 36.5], 0.);
    board(&mut w, id, 1);
    board(&mut w, other, 2);
    w.input(2, 1, gas()).unwrap();
    w.terrain.set([40, 7, 24], STONE);
    let impact = (1..=60)
        .find_map(|seq| advance(&mut w, 1, seq).impact)
        .unwrap();
    assert_eq!(impact.damage, 1);
    let mut expected = w.frontier_snapshot().unwrap();
    assert_eq!(expected.fleet.vehicles[0].assembly.front_axle, Some(0));
    expected.fleet.vehicles[0].revision += 1;
    let peer = w.players[&2].saved_data(B).unwrap();
    lethal(&mut w);
    w.end_life(1);
    assert!(w.awaiting_successor(1));
    assert_eq!(w.frontier_snapshot().unwrap(), expected);
    assert_eq!(w.frontier.fleet.driven_by(2).unwrap().id, other);
    assert_eq!(w.players[&2].connection.inputs.inbox, [(1, gas())]);
    assert_eq!(w.players[&2].saved_data(B).unwrap(), peer);
    assert_eq!(w.frontier.fleet.get(id).unwrap().driver, None);
}

#[test]
fn no_exit_keeps_bag_under_car_until_it_moves() {
    let mut w = world();
    let _a = login(&mut w, 1, A);
    let _b = login(&mut w, 2, B);
    let id = car(&mut w, PARK, 0.);
    board(&mut w, id, 1);
    let seat = w.players[&1].character.body.position;
    let door = exit(&w, 1).unwrap();
    for n in 0..4 {
        let feet = exit(&w, 1).unwrap();
        w.spawn_test_npc(10 + n, feet);
    }
    assert_eq!(exit(&w, 1), Err(Blocked::NoExit));
    let tool = w.players[&1].character.inventory.slots[0].clone().unwrap();
    lethal(&mut w);
    w.end_life(1);
    assert!(w.awaiting_successor(1));
    assert_eq!(w.survival.nearby(seat).next().unwrap().position, seat);
    w.npcs.clear();
    w.players.get_mut(&2).unwrap().character.body.position = door;
    assert!(!w.collect_remains(2));
    board(&mut w, id, 2);
    for seq in 1..=32 {
        assert_eq!(advance(&mut w, 2, seq).stop, None);
    }
    w.unregister_player(2);
    let _again = login(&mut w, 3, B);
    w.players.get_mut(&3).unwrap().character.body.position = PARK;
    pickup(&mut w, 3);
    assert!(w.survival.columns.is_empty());
    assert!(w.players[&3]
        .character
        .inventory
        .iter()
        .any(|item| item == &tool));
}

#[test]
fn blocked_first_door_uses_next_local_exit_even_with_no_spawn() {
    let mut w = world();
    let _a = login(&mut w, 1, A);
    let id = car(&mut w, PARK, std::f32::consts::PI);
    board(&mut w, id, 1);
    let first = exit(&w, 1).unwrap();
    w.spawn_test_npc(19, first);
    w.spawn_sites.clear();
    let next = exit(&w, 1).unwrap();
    assert_ne!(next, first);
    let mut expected = w.frontier.fleet.snapshot();
    expected.vehicles[0].revision += 1;
    lethal(&mut w);
    w.end_life(1);
    assert!(w.awaiting_successor(1));
    assert_eq!(w.survival.nearby(PARK).next().unwrap().position, next);
    assert_eq!(w.frontier.fleet.snapshot(), expected);
}
