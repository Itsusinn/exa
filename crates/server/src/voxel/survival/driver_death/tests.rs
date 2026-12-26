use super::*;
use exa_model::vehicle::CARGO_SLOTS;
use exa_simulation::vehicle::drive;
use fleet::Change;
use test_fixture::driving::{
    advance_queued, block_exits, break_front_axle, change, exit, gas, knife, loaded_car,
    reopen_v29, A, B, PARK, TOOL,
};
pub(super) use test_fixture::driving::{board, car, login, world};
use test_fixture::stack;

mod claims;
mod rejection;

fn scratch() -> tempfile::TempDir {
    crate::test_dir("r7-c3b2b-validation/worlds")
}

fn save_reopen(w: &VoxelWorld, path: &Path) -> VoxelWorld {
    let expected = w.frontier_snapshot().unwrap();
    w.save(path).unwrap();
    reopen_v29(w, path, expected)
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
        assert_eq!(advance_queued(&mut w, 1, seq).stop, None);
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
    let stone = stack("exa:stone", 64);
    for slot in 0..CARGO_SLOTS {
        change(
            &mut w,
            id,
            Change::Deposit {
                slot,
                item: if slot == 8 { knife() } else { stone.clone() },
            },
        );
    }
    board(&mut w, id, 1);
    assert!(advance_queued(&mut w, 1, 1).state.speed_mm_s() > 0);
    let p = w.players.get_mut(&1).unwrap();
    p.character.inventory.slots[1..].fill(Some(stone));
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
    let other = break_front_axle(&mut w, id);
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
    block_exits(&mut w, 1);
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
        assert_eq!(advance_queued(&mut w, 2, seq).stop, None);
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
