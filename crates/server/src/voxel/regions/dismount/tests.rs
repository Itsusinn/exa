//! Synthetic parking and boarding. From the occupied seat onward we use
//! the production fleet, drive solver, ledger, world writer and login path.
use super::*;
use crate::{frontier_data::Transfer, player_data::PlayerData};
use exa_simulation::vehicle::{drive, VehiclePose};
use fleet::{Change, VehicleId};

mod disconnect;
mod obstacles;
mod rejection;
mod reopen;

const A: [u8; 16] = [7; 16];
const B: [u8; 16] = [8; 16];
const TOOL: [u8; 16] = [56; 16];
const PARK: [f32; 3] = [40.5, 7., 30.5];

fn directory() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c3b1-validation/worlds");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn login(w: &mut VoxelWorld, id: u32, uuid: [u8; 16]) -> mpsc::Receiver<ServerMessage> {
    let (tx, rx) = mpsc::channel(512);
    w.register_profile(id, uuid, format!("driver-{}", uuid[0]), tx)
        .unwrap();
    rx
}

fn world() -> VoxelWorld {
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

fn car(w: &mut VoxelWorld, position: [f32; 3], yaw: f32) -> VehicleId {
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

fn board(w: &mut VoxelWorld, id: VehicleId, driver: u32) {
    change(w, id, Change::Board(driver));
    let pose = w.frontier.fleet.driven_by(driver).unwrap().state.pose;
    w.players.get_mut(&driver).unwrap().character.body.position = pose.driver_feet();
}

fn seated() -> VoxelWorld {
    let mut w = world();
    drop(login(&mut w, 1, A));
    let id = car(&mut w, PARK, 0.);
    board(&mut w, id, 1);
    w
}

fn exit(w: &VoxelWorld, id: u32) -> Result<[f32; 3], Blocked> {
    let row = w.frontier.fleet.driven_by(id).unwrap();
    let pose = row.state.pose;
    w.vehicle_neighbors(pose.position(), id, Some(row.id))
        .unwrap()
        .view(&w.terrain)
        .exit(pose)
}

fn projected(frame: &Checkpoint, uuid: [u8; 16]) -> [f32; 3] {
    let record = frame
        .players
        .players
        .iter()
        .find(|p| p.uuid == uuid)
        .unwrap();
    let (body, _) = record.restore().unwrap();
    assert!(body.grounded);
    assert_eq!(body.velocity, [0.; 3]);
    assert!(frame.walking.contains(&body.position));
    body.position
}

fn profile(w: &VoxelWorld, id: u32) -> PlayerData {
    let p = &w.players[&id];
    p.saved_data(p.profile.uuid.unwrap()).unwrap()
}

fn block_exits(w: &mut VoxelWorld, driver: u32) {
    for i in 0..4 {
        let feet = exit(w, driver).unwrap();
        w.spawn_test_npc(driver * 10 + i, feet);
    }
    assert_eq!(exit(w, driver), Err(Blocked::NoExit));
}
