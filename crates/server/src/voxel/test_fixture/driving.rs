//! Synthetic vehicle setup for checkpoint, disconnect and driver death tests.
use crate::frontier_data::{Data, Transfer};
use crate::voxel::*;
use exa_model::vehicle::VehicleSlot;
use exa_simulation::vehicle::{drive, Blocked, VehiclePose};
use fleet::{Change, VehicleId};

pub(in crate::voxel) const A: [u8; 16] = [7; 16];
pub(in crate::voxel) const B: [u8; 16] = [8; 16];
pub(in crate::voxel) const TOOL: [u8; 16] = [56; 16];
pub(in crate::voxel) const PARK: [f32; 3] = [40.5, 7., 30.5];

pub(in crate::voxel) fn login(
    w: &mut VoxelWorld,
    id: u32,
    uuid: [u8; 16],
) -> mpsc::Receiver<ServerMessage> {
    let (tx, rx) = mpsc::channel(512);
    w.register_profile(id, uuid, format!("driver-{}", uuid[0]), tx)
        .unwrap();
    rx
}

pub(in crate::voxel) fn world() -> VoxelWorld {
    let mut w = VoxelWorld::fixture(12345);
    w.npcs.clear();
    w.mode = GameMode::Survival;
    w
}

pub(in crate::voxel) fn knife() -> InventoryEntry {
    InventoryEntry {
        item_id: "exa:craft/stone_knife".into(),
        instance: Some(ItemInstance {
            uuid: TOOL,
            durability: 17,
        }),
        quantity: 1,
    }
}

pub(in crate::voxel) fn change(w: &mut VoxelWorld, id: VehicleId, change: Change) {
    let revision = w.frontier.fleet.get(id).unwrap().revision;
    w.frontier
        .fleet
        .replace(id, revision, change, &w.terrain, &[])
        .unwrap();
}

pub(in crate::voxel) fn car(w: &mut VoxelWorld, position: [f32; 3], yaw: f32) -> VehicleId {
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

pub(in crate::voxel) fn board(w: &mut VoxelWorld, id: VehicleId, driver: u32) {
    change(w, id, Change::Board(driver));
    let pose = w.frontier.fleet.driven_by(driver).unwrap().state.pose;
    w.players.get_mut(&driver).unwrap().character.body.position = pose.driver_feet();
}

pub(in crate::voxel) fn exit(w: &VoxelWorld, id: u32) -> Result<[f32; 3], Blocked> {
    let row = w.frontier.fleet.driven_by(id).unwrap();
    let pose = row.state.pose;
    w.vehicle_neighbors(pose.position(), id, Some(row.id))
        .unwrap()
        .view(&w.terrain)
        .exit(pose)
}

pub(in crate::voxel) fn block_exits(w: &mut VoxelWorld, driver: u32) {
    for i in 0..4 {
        let feet = exit(w, driver).unwrap();
        w.spawn_test_npc(driver * 10 + i, feet);
    }
    assert_eq!(exit(w, driver), Err(Blocked::NoExit));
}

pub(in crate::voxel) fn loaded_car(w: &mut VoxelWorld) -> VehicleId {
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

pub(in crate::voxel) fn gas() -> PlayerInput {
    PlayerInput {
        forward: 1.,
        sprint: true,
        ..Default::default()
    }
}

// Execute exactly one queued input. Checkpoint projection tests drive directly.
pub(in crate::voxel) fn advance_queued(
    w: &mut VoxelWorld,
    driver: u32,
    seq: u32,
) -> drive::DriveStep {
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
    commit_drive(w, driver, step, &local.actors);
    step
}

// A final revision can force parking. Apply the accepted state to the driver.
pub(in crate::voxel) fn commit_drive(
    w: &mut VoxelWorld,
    driver: u32,
    step: drive::DriveStep,
    actors: &[[f32; 3]],
) {
    let car = w.frontier.fleet.driven_by(driver).unwrap();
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
            actors,
        )
        .unwrap();
    w.frontier.energy = energy;
    w.players.get_mut(&driver).unwrap().character.body = receipt.state.driver_body();
    w.advance_calendar().unwrap();
}

pub(in crate::voxel) fn break_front_axle(w: &mut VoxelWorld, id: VehicleId) -> VehicleId {
    let mut assembly = w.frontier.fleet.get(id).unwrap().assembly;
    assembly.impact(VehicleSlot::FrontAxle, 11_900).unwrap();
    change(w, id, Change::Service(assembly));
    let other = car(w, [33.5, 7., 36.5], 0.);
    board(w, id, 1);
    board(w, other, 2);
    w.input(2, 1, gas()).unwrap();
    w.terrain.set([40, 7, 24], STONE);
    let impact = (1..=60)
        .find_map(|seq| advance_queued(w, 1, seq).impact)
        .unwrap();
    assert_eq!(impact.damage, 1);
    other
}

pub(in crate::voxel) fn reopen_v29(w: &VoxelWorld, path: &Path, expected: Data) -> VoxelWorld {
    assert!(std::fs::read(path)
        .unwrap()
        .starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let reopened = VoxelWorld::load(path).unwrap();
    assert_eq!(reopened.frontier_snapshot().unwrap(), expected);
    assert_eq!((reopened.tick, reopened.clock), (w.tick, w.clock));
    reopened
}
