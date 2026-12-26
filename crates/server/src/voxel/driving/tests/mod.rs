//! Fixture only: install and board via Fleet. There is no network path to
//! these seats. From input_for_life onward exercise the real world tick.
use crate::{frontier_data::Transfer, voxel::*};
use exa_model::vehicle::VehicleSlot;
use exa_simulation::vehicle::{
    drive::{self, DriveState, DriveStep},
    VehiclePose,
};
use fleet::{Change, VehicleId, MAX_REVISION};

mod collisions;
mod roads;
mod settlement;

type Receiver = mpsc::Receiver<ServerMessage>;
const PARK: [f32; 3] = [40.5, 7., 30.3];
const TOOL: [u8; 16] = [56; 16];

fn login(w: &mut VoxelWorld, id: u32) -> Receiver {
    // Leave room for clock and world snapshots but not a streamed column.
    let (tx, rx) = mpsc::channel(4);
    assert!(tx.max_capacity() < SECTIONS_PER_COLUMN);
    w.register_profile(id, [id as u8 + 6; 16], format!("driver-{id}"), tx)
        .unwrap();
    rx
}

fn world() -> (VoxelWorld, Receiver) {
    let mut w = VoxelWorld::fixture(12345);
    w.npcs.clear();
    w.mode = GameMode::Survival;
    w.spawn_sites = vec![[28.5, 7., 32.5], [32.5, 7., 32.5]];
    let rx = login(&mut w, 1);
    (w, rx)
}

fn change(w: &mut VoxelWorld, id: VehicleId, edit: Change) {
    let car = w.frontier.fleet.get(id).unwrap();
    let local = w
        .vehicle_neighbors(car.state.pose.position(), car.driver.unwrap_or(0), Some(id))
        .unwrap();
    let revision = car.revision;
    w.frontier
        .fleet
        .replace(id, revision, edit, &w.terrain, &local.actors)
        .unwrap();
}

fn car(w: &mut VoxelWorld, center: [f32; 3]) -> VehicleId {
    facing(w, center, 0.)
}

fn facing(w: &mut VoxelWorld, center: [f32; 3], yaw: f32) -> VehicleId {
    let pose = VehiclePose::new(center, yaw).unwrap();
    let local = w.vehicle_neighbors(center, 0, None).unwrap();
    let id = w
        .frontier
        .fleet
        .create(pose, &w.terrain, &local.actors)
        .unwrap();
    let row = w.frontier.fleet.get(id).unwrap();
    let ctx = row.service_context();
    let mut assembly = row.assembly;
    for slot in VehicleSlot::ALL {
        assembly.install(ctx, slot, slot.part()).unwrap();
    }
    let fuel = assembly.load_one(ctx, "exa:plank").unwrap();
    let energy = w
        .frontier
        .energy
        .preview(Transfer::Load("exa:plank"), 0, fuel)
        .unwrap();
    change(w, id, Change::Service(assembly));
    w.frontier.energy = energy;
    id
}

fn board(w: &mut VoxelWorld, id: VehicleId, driver: u32) {
    change(w, id, Change::Board(driver));
    let pose = w.frontier.fleet.driven_by(driver).unwrap().state.pose;
    let p = w.players.get_mut(&driver).unwrap();
    p.character.body = Body {
        position: pose.driver_feet(),
        ..Default::default()
    };
    p.actions.flying = false;
}

fn seated() -> (VoxelWorld, Receiver) {
    let (mut w, rx) = world();
    let id = car(&mut w, PARK);
    board(&mut w, id, 1);
    (w, rx)
}

fn gas() -> PlayerInput {
    PlayerInput {
        forward: 1.,
        sprint: true,
        yaw: 1.2,
        pitch: -0.3,
        ..Default::default()
    }
}

fn queue(w: &mut VoxelWorld, id: u32, input: PlayerInput) {
    let p = &w.players[&id];
    w.input_for_life(
        id,
        p.character.life.generation,
        p.connection.inputs.received + 1,
        input,
    )
    .unwrap();
}

fn frame(rx: &mut Receiver) -> Snapshot3d {
    let mut result = None;
    while let Ok(message) = rx.try_recv() {
        if let ServerMessage::World3d(world_frame) = message {
            let snapshot = world_frame.snapshot;
            assert!(result.replace(snapshot).is_none());
        }
    }
    result.unwrap()
}

fn check_frame(w: &VoxelWorld, rx: &mut Receiver, id: u32, seq: u32, view: PlayerInput) {
    let snapshot = frame(rx);
    let p = &w.players[&id];
    let car = w.frontier.fleet.driven_by(id).unwrap();
    let pose = car.state.pose;
    let speed = car.state.speed_mm_s();
    assert_eq!(snapshot.seq, seq);
    assert_eq!(p.connection.inputs.snapshot_seq(), seq);
    assert!(!snapshot.flying && !snapshot.body.grounded);
    assert_eq!(snapshot.body, p.character.body);
    assert_eq!(snapshot.body.position, pose.driver_feet());
    assert_eq!(
        snapshot.body.velocity,
        pose.forward().map(|v| v * speed as f32 / 1000.)
    );
    let scene = w.public_scene(id, &snapshot.actors).unwrap();
    let row = scene.vehicle(car.id.get()).unwrap();
    let driver = row.driver.unwrap();
    assert_eq!(row.target.revision, car.revision);
    assert_eq!(
        (row.anchor, row.yaw, row.speed_mm_s),
        (pose.position(), pose.yaw(), speed)
    );
    assert_eq!(row.fuel_millijoules, car.assembly.fuel_millijoules());
    assert_eq!(
        row.durability,
        VehicleSlot::ALL.map(|s| car.assembly.durability(s))
    );
    assert_eq!(
        (driver.player_id, driver.yaw, driver.pitch),
        (id, view.yaw, view.pitch)
    );
}

fn simulate(w: &VoxelWorld, driver: u32, input: PlayerInput) -> DriveStep {
    let car = w.frontier.fleet.driven_by(driver).unwrap();
    let local = w
        .vehicle_neighbors(car.state.pose.position(), driver, Some(car.id))
        .unwrap();
    drive::step(&local.view(&w.terrain), car.state, car.assembly, input).unwrap()
}

// Single driver, possibly alongside other actors. Mirror only receipt policy,
// never reimplement acceleration, steering, collision or fuel consumption.
fn advance(w: &mut VoxelWorld, rx: &mut Receiver) -> DriveStep {
    let p = &w.players[&1];
    let (seq, input) = p.connection.inputs.inbox.front().copied().unwrap_or((
        p.connection.inputs.last_seq,
        PlayerInput {
            yaw: p.character.yaw,
            pitch: p.character.pitch,
            ..Default::default()
        },
    ));
    let step = simulate(w, 1, input);
    let car = w.frontier.fleet.driven_by(1).unwrap();
    let energy = w.frontier.energy;
    let revision =
        car.revision + u64::from(step.state != car.state || step.assembly != car.assembly);
    let state = if revision == MAX_REVISION - 1 {
        DriveState::parked(step.state.pose)
    } else {
        step.state
    };
    let tick = w.tick;
    w.tick();
    assert_eq!(w.tick, tick + 1);
    let car = w.frontier.fleet.driven_by(1).unwrap();
    assert_eq!(car.state, state);
    assert_eq!(car.revision, revision);
    assert_eq!(car.assembly, step.assembly);
    assert_eq!(
        w.frontier.energy.driven_mj(),
        energy.driven_mj() + u128::from(step.spent_millijoules)
    );
    assert_eq!(w.frontier.energy.loaded_mj(), energy.loaded_mj());
    assert_eq!(w.frontier.energy.discarded_mj(), energy.discarded_mj());
    check_frame(w, rx, 1, seq, input);
    step
}

fn drive_once(w: &mut VoxelWorld, rx: &mut Receiver, input: PlayerInput) -> DriveStep {
    queue(w, 1, input);
    advance(w, rx)
}

fn warm_up(w: &mut VoxelWorld, rx: &mut Receiver) {
    for tick in 1..=40 {
        let step = drive_once(w, rx, gas());
        assert_eq!(step.spent_millijoules, 0);
        assert_eq!(step.stop, None);
        assert!(
            !w.take_survival_dirty(),
            "pedal tick {tick} requested a save"
        );
    }
    assert_eq!(
        w.frontier.fleet.driven_by(1).unwrap().state.speed_mm_s(),
        drive::PEDAL_MM_S
    );
}

#[test]
fn invalid_driver_identity_health_or_seat_never_consumes_a_queued_step() {
    let (mut w, mut rx) = seated();
    let _peer = login(&mut w, 2);
    queue(&mut w, 1, gas());
    let car = w.frontier.fleet.driven_by(1).unwrap();
    let before = (
        car.revision,
        car.state,
        car.assembly,
        w.frontier.energy.driven_mj(),
    );
    let body = w.players[&1].character.body;
    let health = w.players[&1].character.hp;
    let second = w.players[&2].profile.uuid;
    let reject = |w: &mut VoxelWorld, reason: &str| {
        let error = w.drive_player(1, PlayerInput::default()).unwrap_err();
        assert_eq!(error.to_string(), reason);
        let car = w.frontier.fleet.driven_by(1).unwrap();
        assert_eq!(
            (
                car.revision,
                car.state,
                car.assembly,
                w.frontier.energy.driven_mj()
            ),
            before
        );
        let fifo = &w.players[&1].connection.inputs;
        assert_eq!(fifo.snapshot_seq(), 0);
        assert_eq!(fifo.inbox.len(), 1);
        assert_eq!(fifo.inbox.front(), Some(&(1, gas())));
    };

    let profile = "invalid driver binding or profile";
    w.players.get_mut(&2).unwrap().profile.uuid = w.players[&1].profile.uuid;
    w.players.get_mut(&1).unwrap().character.body.position[0] += 0.25;
    reject(&mut w, profile);
    w.players.get_mut(&2).unwrap().profile.uuid = second;
    w.players.get_mut(&1).unwrap().character.hp = 101;
    reject(&mut w, profile);
    w.players.get_mut(&1).unwrap().character.hp = health;
    reject(&mut w, "invalid driver seat");

    w.players.get_mut(&1).unwrap().character.body = body;
    assert_eq!(advance(&mut w, &mut rx).state.speed_mm_s(), 150);
    assert!(w.players[&1].connection.inputs.inbox.is_empty());
}

#[test]
fn first_input_moves_the_bound_vehicle_instead_of_walking() {
    let (mut w, mut rx) = seated();
    queue(&mut w, 1, gas());
    let expected = simulate(&w, 1, gas());
    assert_eq!(expected.state.speed_mm_s(), 150);
    w.tick();
    let actual = w.frontier.fleet.driven_by(1).unwrap().state;
    assert_eq!(
        actual, expected.state,
        "acknowledged input must advance the occupied vehicle"
    );
    assert_eq!(actual.pose.yaw(), 0.);
    check_frame(&w, &mut rx, 1, 1, gas());
}

#[test]
fn one_per_tick_then_coast_brake_reverse_and_steer_independently_of_look() {
    let (mut w, mut rx) = seated();
    let turn = PlayerInput {
        strafe: 1.,
        yaw: -2.,
        ..gas()
    };
    let generation = w.players[&1].character.life.generation;
    w.input_for_life(1, generation + 1, 1, turn).unwrap();
    advance(&mut w, &mut rx);
    assert_eq!(w.players[&1].connection.inputs.last_seq, 0);
    queue(&mut w, 1, gas());
    queue(&mut w, 1, turn);
    let first = advance(&mut w, &mut rx);
    assert_eq!(first.state.pose.yaw(), 0.);
    assert_eq!(w.players[&1].connection.inputs.inbox[0], (3, turn));
    let second = advance(&mut w, &mut rx);
    assert!(second.state.pose.yaw() > 0.);
    let coast = advance(&mut w, &mut rx);
    assert_eq!(coast.state.speed_mm_s(), 225);
    assert_eq!(w.players[&1].character.yaw, turn.yaw);
    let brake = PlayerInput { jump: true, ..turn };
    let stopped = drive_once(&mut w, &mut rx, brake);
    assert_eq!(stopped.state, DriveState::parked(coast.state.pose));
    let reverse = PlayerInput {
        forward: -1.,
        ..turn
    };
    let back = drive_once(&mut w, &mut rx, reverse);
    assert_eq!(back.state.speed_mm_s(), -150);
    assert!(back.state.pose.yaw() < stopped.state.pose.yaw());
    assert_eq!(w.frontier.energy.driven_mj(), 0);
}

#[test]
fn stationary_look_and_idle_skip_revisions_and_actions_but_keep_vitals() {
    let (mut w, mut rx) = seated();
    let p = w.players.get_mut(&1).unwrap();
    let wound = &mut p.character.injuries.wounds[BodyPart::LeftArm as usize];
    wound.damage = 80;
    wound.bleeding = 3;
    let mut needs = p.character.needs;
    let inventory = p.character.inventory.clone();
    let feet = p.character.body.position;
    w.ground.items_for_test_mut()[0].position = feet;
    let old = w.frontier.fleet.snapshot();
    w.take_survival_dirty();
    let input = PlayerInput {
        jump: true,
        descend: true,
        attack: true,
        pickup: true,
        strafe: 1.,
        ..gas()
    };
    for n in 1_u32..=50 {
        needs.tick(false);
        if n.is_multiple_of(2) {
            queue(&mut w, 1, input);
        }
        advance(&mut w, &mut rx);
        let p = &w.players[&1];
        assert_eq!(p.character.needs, needs);
        assert_eq!(p.character.hp, if n == 50 { 99 } else { 100 });
        assert_eq!(p.actions.attack_tick, 0);
        assert_eq!(p.pending_sounds(), 0);
        assert_eq!(p.character.inventory, inventory);
        assert_eq!(w.ground.items_for_test().clone()[0].position, feet);
        assert!(!w.take_survival_dirty());
    }
    assert_eq!(w.frontier.fleet.snapshot(), old);
    assert_eq!(w.players[&1].character.recovery.fatigue(), 1);
    assert_ne!(
        w.players[&1].character.thermal,
        thermal::Thermal::new(w.players[&1].character.life.generation)
    );
}
