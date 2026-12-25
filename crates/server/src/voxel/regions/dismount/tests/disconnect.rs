//! Exercise the public teardown and login paths with pre-boarded drivers.
//! The driving command and tick integration are deliberately not prerequisites.
use super::*;

mod obstacles;
mod rejection;

fn scratch() -> tempfile::TempDir {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c3b2a-validation/worlds");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn loaded_car(w: &mut VoxelWorld) -> VehicleId {
    let id = car(w, PARK, 0.);
    change(
        w,
        id,
        Change::Deposit {
            slot: 8,
            item: knife(),
        },
    );
    id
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
fn advance(w: &mut VoxelWorld, seq: u32) -> drive::DriveStep {
    w.input(1, seq, gas()).unwrap();
    let input = w
        .players
        .get_mut(&1)
        .unwrap()
        .connection
        .inputs
        .execute(PlayerInput::default(), |_| {});
    let car = w.frontier.fleet.driven_by(1).unwrap();
    let local = w
        .vehicle_neighbors(car.state.pose.position(), 1, Some(car.id))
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
            Change::Drive { driver: 1, step },
            &w.terrain,
            &local.actors,
        )
        .unwrap();
    w.frontier.energy = energy;
    let body = &mut w.players.get_mut(&1).unwrap().character.body;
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

fn offline(w: &VoxelWorld, feet: Option<[f32; 3]>) -> PlayerData {
    let mut data = profile(w, 1);
    if let Some(position) = feet {
        data.pos = position.map(f64::from);
    }
    data.motion = [0.; 3];
    data.on_ground = feet.is_some();
    data
}

fn save_reopen(w: &VoxelWorld, path: &Path) -> VoxelWorld {
    let expected = w.frontier_snapshot().unwrap();
    let frame = w.snapshot_for(path).unwrap();
    assert_eq!(frame.frontier, expected);
    frame.write().unwrap();
    assert!(fs::read(path)
        .unwrap()
        .starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let reopened = VoxelWorld::load(path).unwrap();
    assert_eq!(reopened.frontier_snapshot().unwrap(), expected);
    assert_eq!((reopened.tick, reopened.clock), (w.tick, w.clock));
    reopened
}

#[test]
fn v29_disconnect_moving_driver_parks_once_before_relogin() {
    let dir = scratch();
    let path = dir.path().join("world.bin");
    let mut w = world();
    let _rx = login(&mut w, 1, A);
    let p = w.players.get_mut(&1).unwrap();
    let personal = p.character.inventory.slots[0]
        .as_ref()
        .unwrap()
        .instance
        .unwrap()
        .uuid;
    p.character.inventory.selected = 2;
    p.character.hp = 83;
    p.character.yaw = 0.7;
    p.character.pitch = -0.23;
    let life = p.character.life;
    let id = loaded_car(&mut w);
    board(&mut w, id, 1);
    for seq in 1..=43 {
        assert_eq!(advance(&mut w, seq).stop, None);
    }
    w.input(1, 44, gas()).unwrap();
    let stream = &w.players[&1].connection.inputs;
    assert_eq!(
        (stream.last_seq, stream.received, stream.inbox.len()),
        (43, 44, 1)
    );
    let car = w.frontier.fleet.driven_by(1).unwrap();
    assert!(car.state.speed_mm_s() > 0);
    let parked = drive::DriveState::parked(car.state.pose);
    let saved = offline(&w, Some(exit(&w, 1).unwrap()));
    let mut expected = w.frontier_snapshot().unwrap();
    let row = &mut expected.fleet.vehicles[0];
    row.revision += 1;
    assert_eq!(row.cargo[8], Some(knife()));
    assert_eq!(row.assembly.rear_axle, Some(89));
    assert_eq!(expected.energy.driven_mj(), 189_000);
    assert_eq!(row.assembly.fuel_millijoules, 59_811_000);
    let before = (w.tick, w.clock);
    assert!(!w.take_survival_dirty());
    assert!(!w.players[&1].connection.tx.is_closed());
    w.unregister_player(1);
    assert!(w.frontier.fleet.driven_by(1).is_none());
    assert_eq!(w.frontier.fleet.get(id).unwrap().driver, None);
    assert_eq!(w.frontier.fleet.get(id).unwrap().state, parked);
    assert_eq!(w.saved_players[&A], saved);
    assert_eq!(w.survival.lives[&A], life);
    assert_eq!(w.player_count(), 0);
    assert!(w.take_survival_dirty());
    assert!(w.industry.interrupted_for_test());
    assert!(industrial_runtime::Runtime::default()
        .advance_online(&mut w, vec![])
        .is_empty());
    assert!(w.industry.interrupted_for_test());
    w.tick(); // Paused world only.
    assert_eq!((w.tick, w.clock), before);
    w.unregister_player(1);
    assert!(!w.take_survival_dirty());
    assert_eq!(w.frontier_snapshot().unwrap(), expected);
    let mut reopened = save_reopen(&w, &path);
    for world in [&mut w, &mut reopened] {
        assert_eq!(world.saved_players[&A], saved);
        assert_eq!(world.frontier.fleet.tool_owner(&TOOL), Some(id));
        assert_eq!(world.frontier.fleet.get(id).unwrap().state, parked);
        assert!(world.restored_instances.contains(&personal));
        let _again = login(world, 9, A);
        world.unregister_player(1);
        assert!(world.input(1, 45, gas()).is_err());
        assert_eq!(world.player_count(), 1);
        assert_eq!(profile(world, 9), saved);
        let p = &world.players[&9];
        assert_eq!(p.character.life, life);
        assert_eq!(
            (p.connection.inputs.received, p.connection.inputs.last_seq),
            (0, 0)
        );
        assert!(p.connection.inputs.inbox.is_empty());
        assert_eq!(p.character.inventory.revision, 0);
        world.input_for_life(9, life.generation, 1, gas()).unwrap();
        assert_eq!(world.frontier_snapshot().unwrap(), expected);
    }
    assert!(reopened.restored_instances.contains(&TOOL));
    let mut twice = save_reopen(&reopened, &path);
    let _again = login(&mut twice, 10, A);
    assert_eq!(profile(&twice, 10), saved);
}

#[test]
fn v29_disconnect_final_revision_after_powered_step_and_closed_tx() {
    let dir = scratch();
    let mut w = world();
    let rx = login(&mut w, 1, A);
    let id = loaded_car(&mut w);
    let mut fleet = w.frontier.fleet.snapshot();
    fleet.vehicles[0].revision = fleet::MAX_REVISION - 45;
    w.frontier.fleet = fleet::Fleet::restore(fleet, &w.terrain, |_| false).unwrap();
    board(&mut w, id, 1);
    for seq in 1..=42 {
        assert_eq!(advance(&mut w, seq).stop, None);
    }
    let last = advance(&mut w, 43);
    assert!(last.state.speed_mm_s() > 0 && last.spent_millijoules > 0);
    let row = w.frontier.fleet.driven_by(1).unwrap();
    assert_eq!(row.revision, fleet::MAX_REVISION - 1);
    assert_eq!(row.state.speed_mm_s(), 0);
    drop(rx);
    assert!(w.players[&1].connection.tx.is_closed());
    let mut expected = w.frontier_snapshot().unwrap();
    expected.fleet.vehicles[0].revision = fleet::MAX_REVISION;
    let saved = offline(&w, Some(exit(&w, 1).unwrap()));
    w.unregister_player(1);
    w.unregister_player(1);
    assert_eq!(w.frontier_snapshot().unwrap(), expected);
    assert_eq!(w.frontier.fleet.get(id).unwrap().driver, None);
    let mut loaded = save_reopen(&w, &dir.path().join("last.bin"));
    let _rx = login(&mut loaded, 3, A);
    assert_eq!(profile(&loaded, 3), saved);
}

#[test]
fn v29_disconnect_broken_axle_via_full_terrain_queue_keeps_other_driver() {
    let dir = scratch();
    let mut w = world();
    let (tx, _rx) = mpsc::channel(1);
    tx.try_send(ServerMessage::Pong { seq: 1 }).unwrap();
    w.register_profile(1, A, "driver-7".into(), tx).unwrap();
    let _peer = login(&mut w, 2, B);
    let id = loaded_car(&mut w);
    let mut assembly = w.frontier.fleet.get(id).unwrap().assembly;
    assembly.impact(VehicleSlot::FrontAxle, 11_900).unwrap();
    change(&mut w, id, Change::Service(assembly));
    let other = car(&mut w, [33.5, 7., 36.5], 0.);
    board(&mut w, id, 1);
    board(&mut w, other, 2);
    w.input(2, 1, gas()).unwrap();
    w.terrain.set([40, 7, 24], STONE);
    let impact = (1..=60)
        .find_map(|seq| advance(&mut w, seq).impact)
        .unwrap();
    assert_eq!(impact.damage, 1);
    let row = w.frontier.fleet.driven_by(1).unwrap();
    assert_eq!(row.state.speed_mm_s(), 0);
    assert_eq!(row.assembly.fields().front_axle, Some(0));
    let saved = offline(&w, Some(exit(&w, 1).unwrap()));
    let mut expected = w.frontier_snapshot().unwrap();
    expected.fleet.vehicles[0].revision += 1;
    let peer = profile(&w, 2);
    let state = w.frontier.fleet.driven_by(2).unwrap().state;
    w.players
        .get_mut(&1)
        .unwrap()
        .view
        .sent_columns
        .insert([2, 1]);
    w.dirty_chunks.insert([32, 0, 16]);
    assert_eq!(w.players[&1].connection.tx.capacity(), 0);
    w.broadcast_terrain();
    assert!(w.take_survival_dirty());
    assert_eq!(w.player_count(), 1);
    assert!(!w.industry.interrupted_for_test());
    assert_eq!(w.frontier_snapshot().unwrap(), expected);
    assert_eq!(w.saved_players[&A], saved);
    assert_eq!(profile(&w, 2), peer);
    assert!(!w.saved_players.contains_key(&B));
    assert_eq!(w.players[&2].connection.inputs.inbox[0], (1, gas()));
    assert_eq!(w.frontier.fleet.get(other).unwrap().driver, Some(2));
    assert_eq!(w.frontier.fleet.driven_by(2).unwrap().state, state);
    let _new = login(&mut w, 3, A);
    w.unregister_player(1);
    assert_eq!(profile(&w, 3), saved);
    assert!(w
        .frontier
        .fleet
        .replace(
            id,
            expected.fleet.vehicles[0].revision,
            Change::Board(3),
            &w.terrain,
            &[]
        )
        .is_err());
    let mut loaded = save_reopen(&w, &dir.path().join("axle.bin"));
    assert_eq!(loaded.frontier_snapshot().unwrap(), expected);
    let _again = login(&mut loaded, 4, A);
    assert_eq!(profile(&loaded, 4), saved);
    w.unregister_player(2);
    assert_eq!(w.player_count(), 1);
    assert!(!w.industry.interrupted_for_test());
    w.unregister_player(3);
    assert!(w.industry.interrupted_for_test());
}
